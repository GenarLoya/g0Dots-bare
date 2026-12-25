//! Backend de Wi-Fi (iwd) y Bluetooth (BlueZ) por D-Bus, en Rust (zbus).
//!
//! Un solo servicio para toda la barra: arranca con ella, lee el estado con
//! `GetManagedObjects` y lo vuelve a leer en cuanto iwd o BlueZ emiten una señal
//! (PropertiesChanged / InterfacesAdded / InterfacesRemoved), así el panel abre con los
//! datos ya listos. Cada 10 s se refresca igualmente (la intensidad de la señal y el
//! ethernet no avisan).
//!
//! Las acciones (`run`) se ejecutan en un hilo de fondo y notifican el resultado con
//! notify-send. Excepciones que siguen en herramientas externas: la contraseña de una
//! red nueva (iwctl, que hace de agente de iwd), el emparejado Bluetooth (bluetoothctl,
//! que hace de agente de BlueZ) y el ethernet (~/.config/scripts/ethernet.sh).

use gpui::{App, AppContext, Entity, Global, SharedString};
use std::{
    collections::HashMap,
    process::Command,
    sync::{OnceLock, mpsc},
    time::Duration,
};
use zbus::{
    MatchRule, blocking::Connection, message::Type as MsgType, zvariant::{OwnedObjectPath, OwnedValue, Value},
};

const IWD: &str = "net.connman.iwd";
const BLUEZ: &str = "org.bluez";

#[derive(Clone, PartialEq, Default, Debug)]
pub struct WifiNet {
    pub path: String,
    pub name: SharedString,
    pub secure: bool,
    pub signal: u32,
    pub connected: bool,
    pub known: bool,
}

#[derive(Clone, PartialEq, Default, Debug)]
pub struct BtDev {
    pub path: String,
    pub mac: String,
    pub name: SharedString,
    /// Icono de BlueZ ("audio-headset", "input-mouse"...).
    pub kind: String,
    pub paired: bool,
    pub connected: bool,
}

#[derive(Clone, PartialEq, Default, Debug)]
pub struct NetState {
    pub loaded: bool,
    pub wifi_on: bool,
    /// Red conectada o estado de iwd ("Disconnected", "Connecting"...).
    pub wifi_state: SharedString,
    pub nets: Vec<WifiNet>,
    /// Ethernet: (estado, encendido); None si no hay interfaces ethernet.
    pub ethernet: Option<(SharedString, bool)>,
    pub bt_on: bool,
    pub bt_scanning: bool,
    pub devs: Vec<BtDev>,
}

impl NetState {
    pub fn bt_connected(&self) -> usize {
        self.devs.iter().filter(|d| d.connected).count()
    }
}

/// Entidad con el último estado; la observan el panel y el módulo Bluetooth.
pub struct Net {
    pub state: NetState,
}

#[derive(Clone)]
pub struct NetEntity(pub Entity<Net>);
impl Global for NetEntity {}

/// Conexión al bus de sistema compartida por lectura, señales y acciones.
fn bus() -> Option<&'static Connection> {
    static BUS: OnceLock<Option<Connection>> = OnceLock::new();
    BUS.get_or_init(|| Connection::system().map_err(|e| log::warn!("D-Bus: {e}")).ok())
        .as_ref()
}

/// Pide releer el estado (señales y acciones).
static DIRTY: OnceLock<mpsc::Sender<()>> = OnceLock::new();

fn refresh_soon() {
    if let Some(tx) = DIRTY.get() {
        let _ = tx.send(());
    }
}

/// Arranca el servicio y registra la entidad global.
pub fn init(cx: &mut App) {
    let entity = cx.new(|_| Net { state: NetState::default() });
    cx.set_global(NetEntity(entity.clone()));

    let (dirty_tx, dirty_rx) = mpsc::channel::<()>();
    let _ = DIRTY.set(dirty_tx);
    let (tx, mut rx) = futures::channel::mpsc::unbounded::<NetState>();

    // Lector: lee al arrancar, tras cada señal (agrupadas en 80 ms) y cada 10 s.
    std::thread::Builder::new()
        .name("net".into())
        .spawn(move || {
            let mut last: Option<NetState> = None;
            let mut eth_every = 0u32;
            let mut ethernet = None;
            loop {
                if eth_every == 0 {
                    ethernet = read_ethernet();
                }
                eth_every = (eth_every + 1) % 3;
                let mut state = read_state();
                state.ethernet = ethernet.clone();
                if last.as_ref() != Some(&state) {
                    if tx.unbounded_send(state.clone()).is_err() {
                        return;
                    }
                    last = Some(state);
                }
                match dirty_rx.recv_timeout(Duration::from_secs(10)) {
                    Ok(()) => {
                        std::thread::sleep(Duration::from_millis(80));
                        while dirty_rx.try_recv().is_ok() {}
                        // Tras una acción el ethernet también puede haber cambiado.
                        eth_every = 0;
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                }
            }
        })
        .ok();

    // Señales de iwd y BlueZ.
    if let Some(conn) = bus() {
        let rules = [
            MatchRule::builder().msg_type(MsgType::Signal).path_namespace("/net/connman/iwd"),
            MatchRule::builder().msg_type(MsgType::Signal).path_namespace("/org/bluez"),
            MatchRule::builder()
                .msg_type(MsgType::Signal)
                .interface("org.freedesktop.DBus.ObjectManager"),
        ];
        for rule in rules {
            let Ok(rule) = rule.and_then(|r| Ok(r.build())) else { continue };
            let conn = conn.clone();
            std::thread::spawn(move || {
                let Ok(it) = zbus::blocking::MessageIterator::for_match_rule(rule, &conn, Some(64))
                else {
                    return;
                };
                for _ in it {
                    refresh_soon();
                }
            });
        }
    }

    cx.spawn(async move |cx| {
        use futures::StreamExt;
        while let Some(state) = rx.next().await {
            entity.update(cx, |n, cx| {
                n.state = state;
                cx.notify();
            });
        }
    })
    .detach();
}

// ---------------------------------------------------------------- Lectura

type Objects = HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>>;

fn managed_objects(conn: &Connection, dest: &str) -> Objects {
    conn.call_method(Some(dest), "/", Some("org.freedesktop.DBus.ObjectManager"), "GetManagedObjects", &())
        .ok()
        .and_then(|m| m.body().deserialize::<Objects>().ok())
        .unwrap_or_default()
}

type Props = HashMap<String, OwnedValue>;

fn get_bool(p: &Props, k: &str) -> bool {
    matches!(p.get(k).map(|v| &**v), Some(Value::Bool(true)))
}

fn get_str(p: &Props, k: &str) -> Option<String> {
    match p.get(k).map(|v| &**v) {
        Some(Value::Str(s)) => Some(s.to_string()),
        Some(Value::ObjectPath(o)) => Some(o.to_string()),
        _ => None,
    }
}

fn get_i16(p: &Props, k: &str) -> Option<i16> {
    match p.get(k).map(|v| &**v) {
        Some(Value::I16(n)) => Some(*n),
        _ => None,
    }
}

fn iface<'a>(objs: &'a Objects, path: &str, name: &str) -> Option<&'a Props> {
    objs.iter().find(|(p, _)| p.as_str() == path).and_then(|(_, i)| i.get(name))
}

/// Primera interfaz Wi-Fi: (ruta, Device, Station si está encendida).
fn wifi_device(objs: &Objects) -> Option<(String, &Props, Option<&Props>)> {
    let mut found: Vec<_> = objs
        .iter()
        .filter_map(|(p, i)| i.get(&format!("{IWD}.Device")).map(|d| (p.to_string(), d, i.get(&format!("{IWD}.Station")))))
        .collect();
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found.into_iter().next()
}

fn is_mac(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 17
        && b.iter().enumerate().all(|(i, c)| {
            if i % 3 == 2 { *c == b':' || *c == b'-' } else { c.is_ascii_hexdigit() }
        })
}

fn read_state() -> NetState {
    let Some(conn) = bus() else {
        return NetState { loaded: true, ..Default::default() };
    };
    let mut s = NetState { loaded: true, ..Default::default() };

    // Wi-Fi.
    let objs = managed_objects(conn, IWD);
    if let Some((dev_path, dev, station)) = wifi_device(&objs) {
        s.wifi_on = get_bool(dev, "Powered");
        if let Some(st) = station.filter(|_| s.wifi_on) {
            let connected = get_str(st, "ConnectedNetwork")
                .and_then(|p| iface(&objs, &p, &format!("{IWD}.Network")))
                .and_then(|n| get_str(n, "Name"));
            let state = get_str(st, "State").unwrap_or_default();
            s.wifi_state = match (&*state, connected) {
                ("connected", Some(n)) => n.into(),
                (st, _) => capitalize(st).into(),
            };
            let ordered = conn
                .call_method(Some(IWD), dev_path.as_str(), Some(&*format!("{IWD}.Station")), "GetOrderedNetworks", &())
                .ok()
                .and_then(|m| m.body().deserialize::<Vec<(OwnedObjectPath, i16)>>().ok())
                .unwrap_or_default();
            s.nets = ordered
                .into_iter()
                .filter_map(|(path, signal)| {
                    let n = iface(&objs, path.as_str(), &format!("{IWD}.Network"))?;
                    let dbm = signal as f32 / 100.;
                    Some(WifiNet {
                        path: path.to_string(),
                        name: get_str(n, "Name").unwrap_or_default().into(),
                        secure: get_str(n, "Type").is_some_and(|t| t != "open"),
                        signal: (2. * (dbm + 100.)).clamp(0., 100.) as u32,
                        connected: get_bool(n, "Connected"),
                        known: get_str(n, "KnownNetwork").is_some(),
                    })
                })
                .take(10)
                .collect();
        } else if !s.wifi_on {
            s.wifi_state = "Off".into();
        }
    } else {
        s.wifi_state = "Unavailable".into();
    }

    // Bluetooth.
    let objs = managed_objects(conn, BLUEZ);
    if let Some(ad) = objs.values().find_map(|i| i.get("org.bluez.Adapter1")) {
        s.bt_on = get_bool(ad, "Powered");
        s.bt_scanning = get_bool(ad, "Discovering");
        let mut devs: Vec<(BtDev, i16)> = objs
            .iter()
            .filter_map(|(path, i)| {
                let d = i.get("org.bluez.Device1")?;
                let mac = get_str(d, "Address")?;
                let name = get_str(d, "Alias").or_else(|| get_str(d, "Name")).unwrap_or_else(|| mac.clone());
                let paired = get_bool(d, "Paired");
                // Los dispositivos sin nombre (solo MAC) que no estén emparejados, fuera.
                if !paired && is_mac(&name) {
                    return None;
                }
                Some((
                    BtDev {
                        path: path.to_string(),
                        mac,
                        name: name.into(),
                        kind: get_str(d, "Icon").unwrap_or_default(),
                        paired,
                        connected: get_bool(d, "Connected"),
                    },
                    get_i16(d, "RSSI").unwrap_or(-999),
                ))
            })
            .collect();
        // Conectados, emparejados y luego por intensidad de señal.
        devs.sort_by(|(a, ra), (b, rb)| {
            (!a.connected, !a.paired, -ra, &a.name).cmp(&(!b.connected, !b.paired, -rb, &b.name))
        });
        s.devs = devs.into_iter().map(|(d, _)| d).take(10).collect();
    }
    s
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

fn script(name: &str) -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
        .join(".config/scripts")
        .join(name)
}

fn read_ethernet() -> Option<(SharedString, bool)> {
    let out = Command::new(script("ethernet.sh")).arg("status").output().ok()?;
    let line = String::from_utf8_lossy(&out.stdout).lines().next()?.to_string();
    let (state, on) = line.split_once('\t')?;
    // Sin interfaces ethernet gestionadas no se muestra la fila.
    let has_links = Command::new("networkctl")
        .args(["list", "--no-legend", "--no-pager"])
        .output()
        .ok()
        .is_some_and(|o| String::from_utf8_lossy(&o.stdout).lines().any(|l| l.split_whitespace().nth(2) == Some("ether")));
    has_links.then(|| (state.to_string().into(), on.trim() == "1"))
}

// ---------------------------------------------------------------- Acciones

#[derive(Clone, Debug)]
pub enum Action {
    WifiToggle,
    WifiScan,
    /// Conectar a una red; con contraseña si es nueva y protegida.
    WifiConnect { path: String, password: Option<String> },
    WifiDisconnect,
    WifiForget { path: String },
    EthernetToggle,
    BtToggle,
    BtScan,
    BtConnect { path: String },
    BtDisconnect { path: String },
    BtForget { path: String },
}

fn notify(app: &str, title: &str, body: &str, ok: bool) {
    let icon = match (app, ok) {
        (_, false) => "dialog-error",
        ("Bluetooth", _) => "bluetooth",
        _ => "network-wireless",
    };
    let _ = Command::new("notify-send")
        .args(["-a", app, "-i", icon, "-u", if ok { "normal" } else { "critical" }, title, body])
        .status();
}

/// Mensaje legible de un error de D-Bus ("net.connman.iwd.Failed: …" -> "…").
fn short(e: &zbus::Error) -> String {
    match e {
        zbus::Error::MethodError(name, msg, _) => msg.clone().unwrap_or_else(|| name.to_string()),
        e => e.to_string(),
    }
}

fn call(conn: &Connection, dest: &str, path: &str, iface: &str, method: &str) -> Result<(), String> {
    conn.call_method(Some(dest), path, Some(iface), method, &()).map(|_| ()).map_err(|e| short(&e))
}

fn set_bool(conn: &Connection, dest: &str, path: &str, iface: &str, prop: &str, v: bool) -> Result<(), String> {
    conn.call_method(
        Some(dest),
        path,
        Some("org.freedesktop.DBus.Properties"),
        "Set",
        &(iface, prop, Value::from(v)),
    )
    .map(|_| ())
    .map_err(|e| short(&e))
}

fn props(conn: &Connection, dest: &str, path: &str, name: &str) -> Props {
    managed_objects(conn, dest)
        .into_iter()
        .find(|(p, _)| p.as_str() == path)
        .and_then(|(_, mut i)| i.remove(name))
        .unwrap_or_default()
}

/// Ejecuta una acción (bloquea: llamar desde un hilo de fondo). Devuelve si salió bien.
pub fn run(action: Action) -> bool {
    let Some(conn) = bus() else { return false };
    let ok = run_on(conn, action);
    refresh_soon();
    ok
}

fn run_on(conn: &Connection, action: Action) -> bool {
    let station = format!("{IWD}.Station");
    match action {
        Action::WifiToggle => {
            let objs = managed_objects(conn, IWD);
            let Some((path, dev, _)) = wifi_device(&objs) else { return false };
            let on = !get_bool(dev, "Powered");
            let r = set_bool(conn, IWD, &path, &format!("{IWD}.Device"), "Powered", on);
            match &r {
                Ok(()) => notify("WiFi", if on { "WiFi on" } else { "WiFi off" }, "", true),
                Err(e) => notify("WiFi", "Could not change WiFi power", e, false),
            }
            r.is_ok()
        }
        Action::WifiScan => {
            let objs = managed_objects(conn, IWD);
            let Some((path, _, _)) = wifi_device(&objs) else { return false };
            // iwd ya puede estar buscando por su cuenta: no es un error.
            let _ = call(conn, IWD, &path, &station, "Scan");
            true
        }
        Action::WifiConnect { path, password } => {
            let net = props(conn, IWD, &path, &format!("{IWD}.Network"));
            let name = get_str(&net, "Name").unwrap_or_default();
            let r = match password {
                None => call(conn, IWD, &path, &format!("{IWD}.Network"), "Connect"),
                // Red nueva: iwctl hace de agente y entrega la contraseña a iwd.
                Some(pw) => {
                    let objs = managed_objects(conn, IWD);
                    let dev = wifi_device(&objs).and_then(|(_, d, _)| get_str(d, "Name")).unwrap_or_default();
                    match Command::new("iwctl")
                        .args(["--passphrase", &pw, "station", &dev, "connect", &name])
                        .output()
                    {
                        Ok(o) if o.status.success() => Ok(()),
                        Ok(_) => Err("Wrong password or network out of range".to_string()),
                        Err(e) => Err(e.to_string()),
                    }
                }
            };
            match &r {
                Ok(()) => notify("WiFi", &format!("Connected to {name}"), "", true),
                Err(e) => notify("WiFi", &format!("Could not connect to {name}"), e, false),
            }
            r.is_ok()
        }
        Action::WifiDisconnect => {
            let objs = managed_objects(conn, IWD);
            let Some((path, _, st)) = wifi_device(&objs) else { return false };
            let name = st
                .and_then(|st| get_str(st, "ConnectedNetwork"))
                .and_then(|p| iface(&objs, &p, &format!("{IWD}.Network")))
                .and_then(|n| get_str(n, "Name"));
            let r = call(conn, IWD, &path, &station, "Disconnect");
            match (&r, name) {
                (Ok(()), Some(n)) => notify("WiFi", &format!("Disconnected from {n}"), "", true),
                (Ok(()), None) => notify("WiFi", "Disconnected", "", true),
                (Err(e), _) => notify("WiFi", "Could not disconnect", e, false),
            }
            r.is_ok()
        }
        Action::WifiForget { path } => {
            let net = props(conn, IWD, &path, &format!("{IWD}.Network"));
            let (Some(known), name) = (get_str(&net, "KnownNetwork"), get_str(&net, "Name").unwrap_or_default())
            else {
                return false;
            };
            let r = call(conn, IWD, &known, &format!("{IWD}.KnownNetwork"), "Forget");
            match &r {
                Ok(()) => notify("WiFi", &format!("Forgot {name}"), "", true),
                Err(e) => notify("WiFi", &format!("Could not forget {name}"), e, false),
            }
            r.is_ok()
        }
        Action::EthernetToggle => {
            Command::new(script("ethernet.sh")).arg("toggle").status().is_ok_and(|s| s.success())
        }
        Action::BtToggle => {
            let objs = managed_objects(conn, BLUEZ);
            let Some((path, ad)) = objs
                .iter()
                .find_map(|(p, i)| i.get("org.bluez.Adapter1").map(|a| (p.to_string(), a)))
            else {
                return false;
            };
            let on = !get_bool(ad, "Powered");
            let r = set_bool(conn, BLUEZ, &path, "org.bluez.Adapter1", "Powered", on);
            match &r {
                Ok(()) => notify("Bluetooth", if on { "Bluetooth on" } else { "Bluetooth off" }, "", true),
                Err(e) => notify("Bluetooth", "Could not change Bluetooth power", e, false),
            }
            r.is_ok()
        }
        Action::BtScan => {
            let objs = managed_objects(conn, BLUEZ);
            let Some(path) = objs.iter().find(|(_, i)| i.contains_key("org.bluez.Adapter1")).map(|(p, _)| p.to_string())
            else {
                return false;
            };
            // La búsqueda va ligada a esta conexión (que vive con la barra): 15 s.
            if call(conn, BLUEZ, &path, "org.bluez.Adapter1", "StartDiscovery").is_err() {
                return false;
            }
            let conn = conn.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(15));
                let _ = call(&conn, BLUEZ, &path, "org.bluez.Adapter1", "StopDiscovery");
                refresh_soon();
            });
            true
        }
        Action::BtConnect { path } => {
            let dev = props(conn, BLUEZ, &path, "org.bluez.Device1");
            let mac = get_str(&dev, "Address").unwrap_or_default();
            let name = get_str(&dev, "Alias").unwrap_or_else(|| mac.clone());
            if !get_bool(&dev, "Paired") {
                // bluetoothctl hace de agente para el emparejado (PIN, confirmación...).
                let paired = Command::new("timeout")
                    .args(["40", "bluetoothctl", "pair", &mac])
                    .output()
                    .is_ok_and(|o| o.status.success());
                if !paired {
                    notify("Bluetooth", &format!("Could not pair with {name}"), "", false);
                    return false;
                }
                let _ = set_bool(conn, BLUEZ, &path, "org.bluez.Device1", "Trusted", true);
            }
            let r = call(conn, BLUEZ, &path, "org.bluez.Device1", "Connect");
            match &r {
                Ok(()) => notify("Bluetooth", &format!("Connected to {name}"), "", true),
                Err(e) => notify("Bluetooth", &format!("Could not connect to {name}"), e, false),
            }
            r.is_ok()
        }
        Action::BtDisconnect { path } => {
            let dev = props(conn, BLUEZ, &path, "org.bluez.Device1");
            let name = get_str(&dev, "Alias").unwrap_or_default();
            let r = call(conn, BLUEZ, &path, "org.bluez.Device1", "Disconnect");
            match &r {
                Ok(()) => notify("Bluetooth", &format!("Disconnected from {name}"), "", true),
                Err(e) => notify("Bluetooth", &format!("Could not disconnect from {name}"), e, false),
            }
            r.is_ok()
        }
        Action::BtForget { path } => {
            let dev = props(conn, BLUEZ, &path, "org.bluez.Device1");
            let name = get_str(&dev, "Alias").unwrap_or_default();
            let adapter = get_str(&dev, "Adapter").unwrap_or_else(|| "/org/bluez/hci0".into());
            let Ok(dev_path) = zbus::zvariant::ObjectPath::try_from(path.as_str()) else { return false };
            let r = conn
                .call_method(Some(BLUEZ), adapter.as_str(), Some("org.bluez.Adapter1"), "RemoveDevice", &(dev_path,))
                .map(|_| ())
                .map_err(|e| short(&e));
            match &r {
                Ok(()) => notify("Bluetooth", &format!("Forgot {name}"), "", true),
                Err(e) => notify("Bluetooth", &format!("Could not forget {name}"), e, false),
            }
            r.is_ok()
        }
    }
}
