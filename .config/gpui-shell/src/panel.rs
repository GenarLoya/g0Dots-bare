//! Panel de control "líquido" al estilo de la configuración rápida de Windows 11.
//!
//! Sale de la esquina superior derecha: pegado a la barra y al borde derecho de la
//! pantalla, con esquinas cóncavas en las dos uniones. Nace con el ancho de la bandeja
//! y se estira hacia la izquierda y hacia abajo con un rebote elástico; al cerrarse se
//! recoge en la esquina. Al cambiar de vista la altura se ajusta con suavidad.
//!
//! Vista principal: mosaicos (Wi-Fi, Bluetooth, No molestar, tema, micrófono,
//! captura), deslizadores de volumen y brillo, estadísticas fijables en la barra y pie
//! con la batería y el apagado. Wi-Fi y Bluetooth tienen su propia vista: conectar (con
//! contraseña en el propio panel), desconectar, olvidar, buscar y, en Wi-Fi, el
//! ethernet. Los datos de red vienen del backend D-Bus (net.rs), siempre al día.
//!
//! Teclado: el popup cuelga de una barra sin teclado (keyboard_interactivity None, que
//! gpui no deja cambiar), así que nunca recibe teclas. Mientras el panel está abierto,
//! una capa layer-shell transparente de pantalla completa con teclado exclusivo
//! (`Catcher`) recoge las teclas y se las pasa al panel, y un clic en ella (fuera del
//! panel) lo cierra. Hyprland pinta los popups por encima de esa capa, así que no tapa
//! el panel. Navegación como en Walker: flechas/Tab entre elementos (por posición en
//! pantalla), Enter/Espacio para activar, ←/→ en los deslizadores, Esc atrás/cerrar.

use crate::{
    modules::tray::{battery_icon, volume_icon},
    net::{self, Action, BtDev, NetEntity, NetState, WifiNet},
    shared::{Pins, Shared, Stat},
    source::{level, poll},
    theme::Theme,
    widgets::{battery, ring_sized, run},
};
use gpui::{
    AnyElement, AnyWindowHandle, App, Bounds, ClickEvent, Context, FocusHandle, FontWeight, Hsla,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, PathBuilder, Pixels,
    Point, Render, SharedString, WeakEntity, Window, WindowBackgroundAppearance, WindowBounds,
    WindowKind, WindowOptions, canvas, div, layer_shell::*, point, popup::*, prelude::*, px, size,
};
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    process::Command,
    rc::Rc,
    time::{Duration, Instant},
};

/// Ancho del cuerpo del panel.
const W: f32 = 380.;
/// Altura máxima del cuerpo.
const MAX_H: f32 = 640.;
/// Radio de las esquinas cóncavas de unión (con la barra y con el borde derecho).
const FILLET: f32 = 16.;
/// Radio de la esquina inferior izquierda.
const RADIUS: f32 = 18.;
const OPEN_MS: f32 = 460.;
const CLOSE_MS: f32 = 240.;
/// Separación interior.
const PAD: f32 = 14.;
/// Paso de los deslizadores con el teclado.
const STEP: u32 = 5;
/// Cambio de vista: salida del contenido viejo y entrada del nuevo.
const OUT_MS: f32 = 110.;
const IN_MS: f32 = 260.;
/// Desplazamiento lateral del contenido al cambiar de vista.
const SLIDE: f32 = 18.;
/// Muelle de la altura: rigidez y amortiguación (algo por debajo de la crítica, para
/// un pequeño rebote "líquido").
const SPRING_K: f32 = 320.;
const SPRING_DAMP: f32 = 0.78;

// ---------------------------------------------------------------- Datos

fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
}

fn command_ok(cmd: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(cmd).args(args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

#[derive(Clone, PartialEq, Default)]
struct Data {
    // De net.rs (Wi-Fi, ethernet y Bluetooth).
    loaded: bool,
    wifi_on: bool,
    wifi_state: SharedString,
    nets: Vec<WifiNet>,
    /// Ethernet: (estado, encendido); None si no hay interfaces ethernet.
    ethernet: Option<(SharedString, bool)>,
    bt_on: bool,
    bt_scanning: bool,
    devs: Vec<BtDev>,
    dnd: bool,
    theme_auto: bool,
    mic_muted: bool,
    /// Brillo 0..=100 (None si no hay pantalla con retroiluminación).
    brightness: Option<u32>,
}

/// Lo que el panel lee por su cuenta (rápido: sin scripts).
#[derive(Clone, PartialEq, Default)]
struct Local {
    dnd: bool,
    theme_auto: bool,
    mic_muted: bool,
    brightness: Option<u32>,
}

impl Data {
    fn set_net(&mut self, n: &NetState) {
        self.loaded = n.loaded;
        self.wifi_on = n.wifi_on;
        self.wifi_state = n.wifi_state.clone();
        self.nets = n.nets.clone();
        self.ethernet = n.ethernet.clone();
        self.bt_on = n.bt_on;
        self.bt_scanning = n.bt_scanning;
        self.devs = n.devs.clone();
    }

    fn set_local(&mut self, l: Local) {
        self.dnd = l.dnd;
        self.theme_auto = l.theme_auto;
        self.mic_muted = l.mic_muted;
        self.brightness = l.brightness;
    }
}

fn brightness() -> Option<u32> {
    let dir = std::fs::read_dir("/sys/class/backlight").ok()?.flatten().next()?.path();
    let read = |f: &str| -> Option<f32> {
        std::fs::read_to_string(dir.join(f)).ok()?.trim().parse().ok()
    };
    let (cur, max) = (read("brightness")?, read("max_brightness")?);
    (max > 0.).then(|| (cur / max * 100.).round() as u32)
}

fn read_local() -> Local {
    Local {
        dnd: command_ok("makoctl", &["mode"]).is_some_and(|s| s.lines().any(|l| l == "do-not-disturb")),
        theme_auto: std::fs::read_to_string(home().join(".config/theme/mode"))
            .is_ok_and(|s| s.trim() == "auto"),
        mic_muted: command_ok("wpctl", &["get-volume", "@DEFAULT_AUDIO_SOURCE@"])
            .is_some_and(|s| s.contains("MUTED")),
        brightness: brightness(),
    }
}

// ---------------------------------------------------------------- Animación

fn ease_out_cubic(t: f32) -> f32 {
    1. - (1. - t).powi(3)
}

/// Rebote elástico suave: pasa de 1 y vuelve (efecto "gota").
fn ease_out_back(t: f32) -> f32 {
    let (c1, c3) = (1.3, 2.3);
    1. + c3 * (t - 1.).powi(3) + c1 * (t - 1.).powi(2)
}

/// Depuración: GPUI_SHELL_ANIM_SLOW=N ralentiza las animaciones N veces.
fn slow() -> f32 {
    static SLOW: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *SLOW.get_or_init(|| {
        std::env::var("GPUI_SHELL_ANIM_SLOW").ok().and_then(|v| v.parse().ok()).unwrap_or(1.)
    })
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

// ---------------------------------------------------------------- Panel

/// Dónde está el panel.
#[derive(Clone)]
struct Placement {
    parent: AnyWindowHandle,
    /// x del popup respecto a la barra.
    x: f32,
    /// Ancho de la bandeja: de ahí nace la gota.
    start_w: f32,
    bar: gpui::Size<Pixels>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum View {
    Main,
    Wifi,
    Bluetooth,
}

impl View {
    pub fn parse(s: &str) -> Option<View> {
        match s {
            "" | "main" => Some(View::Main),
            "wifi" | "network" | "net" => Some(View::Wifi),
            "bluetooth" | "bt" => Some(View::Bluetooth),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Slider {
    Volume,
    Brightness,
}

/// Contraseña que se está escribiendo para una red nueva.
#[derive(Clone, Default)]
struct Password {
    path: String,
    name: SharedString,
    text: String,
    reveal: bool,
    /// El último intento falló.
    failed: bool,
}

type Track = Rc<Cell<Bounds<Pixels>>>;

/// Acción de un elemento: la misma para el clic y para Enter.
type Act = Rc<dyn Fn(&mut Panel, &mut Context<Panel>)>;

fn act(f: impl Fn(&mut Panel, &mut Context<Panel>) + 'static) -> Act {
    Rc::new(f)
}

/// Forma del anillo de selección.
#[derive(Clone, Copy)]
enum Ring {
    All(f32),
    Left(f32),
    Right(f32),
    Full,
}

/// Elemento navegable con el teclado (se registra en cada render, en orden).
struct NavItem {
    bounds: Track,
    action: Option<Act>,
    slider: Option<Slider>,
    /// Destino inicial al entrar en una vista con el teclado.
    primary: bool,
}

pub struct Panel {
    place: Placement,
    data: Data,
    view: View,
    /// Vista con la que se abrió (atajo Super+Shift+N/B: Wi-Fi/Bluetooth). Esc vuelve a
    /// ella y, estando en ella, cierra el panel.
    root: View,
    opened: Instant,
    closing: Option<Instant>,
    /// Altura natural del contenido (medida tras el layout) y la que se dibuja, que la
    /// persigue con un muelle (velocidad y último fotograma).
    content_h: Option<f32>,
    shown_h: f32,
    velocity: f32,
    last_frame: Option<Instant>,
    /// Cambio de vista en curso: (destino, inicio, hacia una sub-vista).
    leaving: Option<(View, Instant, bool)>,
    /// Entrada de la vista nueva: (inicio, hacia una sub-vista).
    entering: Option<(Instant, bool)>,
    /// Opacidad y desplazamiento del contenido en este fotograma.
    content_fx: (f32, f32),
    /// Deslizador que se está arrastrando, su valor local y el último enviado.
    drag: Option<(Slider, u32)>,
    sent: Option<u32>,
    tracks: (Track, Track),
    /// Acción en curso ("net:<path>", "bt:<path>", "wifi-scan"...): su fila muestra "…".
    busy: Option<String>,
    password: Option<Password>,
    /// Capa que recoge el teclado y los clics de fuera.
    catcher: Option<AnyWindowHandle>,
    catcher_pending: bool,
    nav: RefCell<Vec<NavItem>>,
    sel: Option<usize>,
    /// Se está usando el teclado: se ve el anillo de selección.
    keyboard: bool,
}

impl Panel {
    fn new(place: Placement, view: View, cx: &mut Context<Self>) -> Self {
        let tracks = (Rc::new(Cell::new(Bounds::default())), Rc::new(Cell::new(Bounds::default())));
        let mut panel = Panel {
            place,
            data: Data::default(),
            view,
            root: view,
            opened: Instant::now(),
            closing: None,
            content_h: None,
            shown_h: 0.,
            velocity: 0.,
            last_frame: None,
            leaving: None,
            entering: None,
            content_fx: (1., 0.),
            drag: None,
            sent: None,
            tracks,
            busy: None,
            password: None,
            catcher: None,
            catcher_pending: false,
            nav: RefCell::new(Vec::new()),
            sel: None,
            keyboard: false,
        };
        // Wi-Fi y Bluetooth: ya los tiene el backend (sin espera al abrir).
        let net = cx.global::<NetEntity>().0.clone();
        panel.data.set_net(&net.read(cx).state);
        cx.observe(&net, |this: &mut Self, net, cx| {
            this.data.set_net(&net.read(cx).state);
            cx.notify();
        })
        .detach();
        panel.data.set_local(read_local());
        poll(cx, "panel", Duration::from_secs(2), read_local, |this: &mut Self, l, cx| {
            this.data.set_local(l);
            cx.notify();
        });
        // Depuración: GPUI_SHELL_DEBUG_PASSWORD=<red> abre su contraseña (sin clics).
        if let Ok(name) = std::env::var("GPUI_SHELL_DEBUG_PASSWORD") {
            if let Some(n) = panel.data.nets.iter().find(|n| n.name.as_ref() == name) {
                panel.password = Some(Password { path: n.path.clone(), name: n.name.clone(), ..Default::default() });
            }
        }
        // Volumen, batería y estadísticas en vivo (los mismos datos que la barra).
        let s = cx.global::<Shared>();
        let (vol, bat, cpu, mem) = (s.vol.clone(), s.bat.clone(), s.cpu.clone(), s.mem.clone());
        cx.observe(&vol, |_, _, cx| cx.notify()).detach();
        cx.observe(&bat, |_, _, cx| cx.notify()).detach();
        cx.observe(&cpu, |_, _, cx| cx.notify()).detach();
        cx.observe(&mem, |_, _, cx| cx.notify()).detach();
        cx.on_release(|this: &mut Self, cx| this.drop_catcher(cx)).detach();
        // Depuración: GPUI_SHELL_DEBUG_KEYS="down right enter" pulsa esas teclas (una
        // cada 400 ms, tras abrir) para probar la navegación sin teclado.
        if let Ok(keys) = std::env::var("GPUI_SHELL_DEBUG_KEYS") {
            let keys: Vec<&'static str> = Box::leak(keys.into_boxed_str()).split_whitespace().collect();
            cx.spawn(async move |this, cx| {
                for k in keys {
                    cx.background_executor().timer(Duration::from_millis(400)).await;
                    // "wait": solo una pausa más.
                    let Ok(keystroke) = gpui::Keystroke::parse(k).map_err(|_| ()).and_then(|ks| if k == "wait" { Err(()) } else { Ok(ks) }) else { continue };
                    let ev = KeyDownEvent { keystroke, is_held: false, prefer_character_input: false };
                    if this.update(cx, |p, cx| p.on_key(&ev, cx)).is_err() {
                        return;
                    }
                }
            })
            .detach();
        }
        panel
    }

    /// Empieza la animación de cierre; la ventana se elimina al terminar. El teclado
    /// vuelve a su ventana al instante.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        if self.closing.is_none() {
            self.closing = Some(Instant::now());
            self.drop_catcher(cx);
            cx.notify();
        }
    }

    pub fn view(&self) -> View {
        self.view
    }

    /// Cambio de vista por atajo: pasa a ser la vista de entrada.
    pub fn open_view(&mut self, view: View, cx: &mut Context<Self>) {
        self.root = view;
        self.set_view(view, cx);
    }

    /// Cambia de vista con transición: el contenido actual sale y entra el nuevo (ver
    /// `progress`). Antes de terminar de abrirse, al instante.
    pub fn set_view(&mut self, view: View, cx: &mut Context<Self>) {
        let target = self.leaving.map(|(v, _, _)| v).unwrap_or(self.view);
        if view == target {
            return;
        }
        let opening = self.opened.elapsed().as_secs_f32() * 1000. < OPEN_MS * slow();
        if opening || self.closing.is_some() {
            self.swap_view(view, false);
            self.entering = None;
        } else {
            // Hacia una sub-vista el contenido sale por la izquierda; al volver, por la
            // derecha.
            let forward = view != View::Main;
            self.leaving = Some((view, Instant::now(), forward));
        }
        cx.notify();
    }

    fn swap_view(&mut self, view: View, forward: bool) {
        self.view = view;
        self.password = None;
        self.sel = None;
        self.leaving = None;
        self.entering = Some((Instant::now(), forward));
    }

    // ------------------------------------------------------------ Capa de teclado

    fn open_catcher(&mut self, cx: &mut Context<Self>) {
        if self.closing.is_some() || self.catcher.is_some() || self.catcher_pending {
            return;
        }
        self.catcher_pending = true;
        let panel = cx.entity().downgrade();
        let task = cx.open_window(
            WindowOptions {
                titlebar: None,
                // Tamaño 0 + anclada a los cuatro bordes = toda la pantalla (bajo la barra).
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: point(px(0.), px(0.)),
                    size: size(px(0.), px(0.)),
                })),
                app_id: Some("gpui-shell".to_string()),
                window_background: WindowBackgroundAppearance::Transparent,
                kind: WindowKind::LayerShell(LayerShellOptions {
                    namespace: "gpui-shell-input".to_string(),
                    layer: Layer::Top,
                    anchor: Anchor::TOP | Anchor::RIGHT | Anchor::BOTTOM | Anchor::LEFT,
                    exclusive_zone: None,
                    keyboard_interactivity: KeyboardInteractivity::Exclusive,
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |window, cx| cx.new(|cx| Catcher::new(panel, window, cx)),
        );
        cx.spawn(async move |this, cx| {
            let handle: Option<AnyWindowHandle> = task.await.ok().map(Into::into);
            let _ = this.update(cx, |this, cx| {
                this.catcher_pending = false;
                this.catcher = handle;
                // Se cerró mientras se abría.
                if this.closing.is_some() {
                    this.drop_catcher(cx);
                }
            });
        })
        .detach();
    }

    fn drop_catcher(&mut self, cx: &mut App) {
        if let Some(h) = self.catcher.take() {
            cx.defer(move |cx| {
                let _ = h.update(cx, |_, window, _| window.remove_window());
            });
        }
    }

    // ------------------------------------------------------------ Acciones

    /// Lanza una acción del backend en segundo plano. `busy`: clave de la fila que
    /// muestra "…" mientras tanto. El estado nuevo llega solo (señales de D-Bus).
    fn act(
        &mut self,
        action: Action,
        busy: Option<String>,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, bool) + 'static,
    ) {
        self.busy = busy;
        cx.notify();
        let work = cx.background_spawn(async move { net::run(action) });
        cx.spawn(async move |this, cx| {
            let ok = work.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = None;
                done(this, ok);
                cx.notify();
            });
        })
        .detach();
    }

    fn simple(&mut self, action: Action, busy: Option<String>, cx: &mut Context<Self>) {
        self.act(action, busy, cx, |_, _| {});
    }

    /// Clic en una red: desconectar, conectar o pedir la contraseña.
    fn click_network(&mut self, net: &WifiNet, cx: &mut Context<Self>) {
        let key = format!("net:{}", net.path);
        if net.connected {
            self.simple(Action::WifiDisconnect, Some(key), cx);
        } else if net.known || !net.secure {
            self.simple(Action::WifiConnect { path: net.path.clone(), password: None }, Some(key), cx);
        } else {
            self.password = Some(Password {
                path: net.path.clone(),
                name: net.name.clone(),
                ..Default::default()
            });
            cx.notify();
        }
    }

    fn submit_password(&mut self, cx: &mut Context<Self>) {
        let Some(pw) = self.password.as_ref().filter(|p| !p.text.is_empty()) else {
            return;
        };
        let (path, text) = (pw.path.clone(), pw.text.clone());
        self.act(
            Action::WifiConnect { path: path.clone(), password: Some(text) },
            Some(format!("net:{path}")),
            cx,
            |this, ok| match (&mut this.password, ok) {
                (_, true) => this.password = None,
                (Some(p), false) => {
                    p.failed = true;
                    p.text.clear();
                }
                _ => {}
            },
        );
    }

    fn set_slider(&mut self, slider: Slider, pct: u32) {
        match slider {
            Slider::Volume => run(&format!("wpctl set-volume -l 1 @DEFAULT_AUDIO_SINK@ {pct}%")),
            Slider::Brightness => {
                // Nunca a 0: la pantalla quedaría negra.
                let pct = pct.max(1);
                run(&format!("brightnessctl -q set {pct}%"));
                self.data.brightness = Some(pct);
            }
        }
    }

    /// Valor del deslizador según la x del ratón; manda el cambio si es distinto.
    fn slide(&mut self, slider: Slider, x: Pixels, cx: &mut Context<Self>) {
        let track = match slider {
            Slider::Volume => self.tracks.0.get(),
            Slider::Brightness => self.tracks.1.get(),
        };
        if track.size.width <= px(0.) {
            return;
        }
        let frac = ((x - track.left()) / track.size.width).clamp(0., 1.);
        let pct = (frac * 100.).round() as u32;
        self.drag = Some((slider, pct));
        if self.sent != Some(pct) {
            self.sent = Some(pct);
            self.set_slider(slider, pct);
        }
        cx.notify();
    }

    fn slider_value(&self, slider: Slider, cx: &App) -> u32 {
        match slider {
            Slider::Volume => cx.global::<Shared>().vol.read(cx).pct.unwrap_or(0),
            Slider::Brightness => self.data.brightness.unwrap_or(0),
        }
    }

    // ------------------------------------------------------------ Teclado

    pub fn on_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        let (ctrl, shift) = (ev.keystroke.modifiers.control, ev.keystroke.modifiers.shift);
        if let Some(pw) = &mut self.password {
            match key {
                "escape" => self.password = None,
                "enter" => return self.submit_password(cx),
                "backspace" if ctrl => pw.text.clear(),
                "backspace" => {
                    pw.text.pop();
                }
                "v" if ctrl => {
                    if let Some(t) = cx.read_from_clipboard().and_then(|c| c.text()) {
                        pw.text.push_str(t.trim_end_matches(['\n', '\r']));
                    }
                }
                // Tab / flechas: salir del campo y seguir navegando.
                "tab" | "up" | "down" => {
                    self.password = None;
                    self.keyboard = true;
                }
                _ if !ctrl => {
                    if let Some(ch) = &ev.keystroke.key_char {
                        pw.text.push_str(ch);
                        pw.failed = false;
                    }
                }
                _ => {}
            }
            cx.notify();
            return;
        }
        let was_keyboard = self.keyboard;
        self.keyboard = true;
        let selected = self.sel.filter(|&i| i < self.nav.borrow().len());
        let slider = selected.and_then(|i| self.nav.borrow()[i].slider);
        match key {
            "escape" if self.view != self.root => {
                let root = self.root;
                self.set_view(root, cx);
            }
            "escape" => self.close(cx),
            // La primera tecla solo muestra dónde está la selección.
            _ if !was_keyboard || selected.is_none() => {
                self.sel = self.first_primary();
            }
            "left" | "right" if slider.is_some() => {
                let s = slider.unwrap_or(Slider::Volume);
                let v = self.slider_value(s, cx);
                let v = if key == "left" { v.saturating_sub(STEP) } else { (v + STEP).min(100) };
                self.set_slider(s, v);
            }
            "up" => self.step(0., -1.),
            "down" => self.step(0., 1.),
            "left" => self.step(-1., 0.),
            "right" => self.step(1., 0.),
            "tab" => {
                let n = self.nav.borrow().len();
                if let Some(i) = selected.filter(|_| n > 0) {
                    self.sel = Some(if shift { (i + n - 1) % n } else { (i + 1) % n });
                }
            }
            "enter" | "space" => {
                let action = selected.and_then(|i| self.nav.borrow()[i].action.clone());
                if let Some(a) = action {
                    a(self, cx);
                }
            }
            _ => {}
        }
        cx.notify();
    }

    fn first_primary(&self) -> Option<usize> {
        let nav = self.nav.borrow();
        nav.iter().position(|n| n.primary).or((!nav.is_empty()).then_some(0))
    }

    /// Mueve la selección al elemento más cercano en la dirección (dx, dy).
    fn step(&mut self, dx: f32, dy: f32) {
        let nav = self.nav.borrow();
        let Some(cur) = self.sel.filter(|&i| i < nav.len()) else { return };
        let center = |b: Bounds<Pixels>| -> Point<f32> {
            let c = b.center();
            point(f32::from(c.x), f32::from(c.y))
        };
        let c = center(nav[cur].bounds.get());
        let best = nav
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != cur)
            .filter_map(|(i, n)| {
                let p = center(n.bounds.get());
                let (ox, oy) = (p.x - c.x, p.y - c.y);
                // Avance en la dirección pedida y desvío perpendicular.
                let (main, cross) = if dx != 0. { (ox * dx, oy) } else { (oy * dy, ox) };
                (main > 4.).then_some((i, main + cross.abs() * 2.))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i);
        drop(nav);
        if let Some(i) = best {
            self.sel = Some(i);
        }
    }

    /// Registra `el` como navegable y le pone el anillo si está seleccionado.
    fn nav(
        &self,
        el: impl IntoElement,
        ring: Ring,
        action: Option<Act>,
        slider: Option<Slider>,
        primary: bool,
        t: &Theme,
    ) -> gpui::Div {
        let mut nav = self.nav.borrow_mut();
        let i = nav.len();
        let bounds: Track = Rc::new(Cell::new(Bounds::default()));
        nav.push(NavItem { bounds: bounds.clone(), action, slider, primary });
        let selected = self.keyboard && self.sel == Some(i);
        let ring_color = t.fg;
        div()
            .relative()
            .child(el)
            .child(canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {}).absolute().size_full())
            .when(selected, |d| {
                let r = div().absolute().inset_0().border_2().border_color(ring_color);
                d.child(match ring {
                    Ring::All(v) => r.rounded(px(v)),
                    Ring::Left(v) => r.rounded_l(px(v)),
                    Ring::Right(v) => r.rounded_r(px(v)),
                    Ring::Full => r.rounded_full(),
                })
            })
    }

    // ------------------------------------------------------------ Animación

    /// Progreso de la forma: (ancho 0..1, alto 0..~1.1, opacidad del contenido).
    fn progress(&mut self, window: &mut Window) -> Option<(f32, f32, f32)> {
        let t = (self.opened.elapsed().as_secs_f32() * 1000. / (OPEN_MS * slow())).min(1.);
        let (mut w, mut h, mut o) = (
            ease_out_cubic((t * 1.2).min(1.)),
            ease_out_back(t),
            ((t - 0.45) / 0.55).clamp(0., 1.),
        );
        let mut animating = t < 1.;
        if let Some(c) = self.closing {
            let k = (c.elapsed().as_secs_f32() * 1000. / (CLOSE_MS * slow())).min(1.);
            if k >= 1. {
                return None;
            }
            let e = 1. - ease_out_cubic(k);
            w = w.min(e);
            h = h.min(e);
            o = o.min(((1. - k) * 2. - 1.).clamp(0., 1.));
            animating = true;
        }
        // Cambio de vista por fases: sale el contenido viejo, se cambia, entra el nuevo.
        let now = Instant::now();
        let mut fx = (1., 0.);
        if let Some((to, start, forward)) = self.leaving {
            let k = (start.elapsed().as_secs_f32() * 1000. / (OUT_MS * slow())).min(1.);
            let dir = if forward { -1. } else { 1. };
            fx = (1. - ease_out_cubic(k), dir * SLIDE * 0.6 * ease_out_cubic(k));
            if k >= 1. {
                self.swap_view(to, forward);
                fx = (0., -dir * SLIDE);
            }
            animating = true;
        } else if let Some((start, forward)) = self.entering {
            let k = (start.elapsed().as_secs_f32() * 1000. / (IN_MS * slow())).min(1.);
            let e = ease_out_cubic(k);
            let dir = if forward { 1. } else { -1. };
            fx = (e, dir * SLIDE * (1. - e));
            if k >= 1. {
                self.entering = None;
            }
            animating = true;
        }
        self.content_fx = fx;

        // La altura dibujada sigue a la del contenido con un muelle (por tiempo, no por
        // fotograma: igual de fluido a cualquier tasa de refresco).
        let dt = self
            .last_frame
            .map(|t| (now - t).as_secs_f32() / slow())
            .unwrap_or(0.)
            .min(1. / 30.);
        self.last_frame = Some(now);
        if let Some(target) = self.content_h.map(|h| h.min(MAX_H)) {
            let damping = 2. * SPRING_K.sqrt() * SPRING_DAMP;
            // Pasos pequeños para que el muelle sea estable.
            let steps = (dt / 0.004).ceil().max(1.) as u32;
            let h = dt / steps as f32;
            for _ in 0..steps {
                let accel = SPRING_K * (target - self.shown_h) - damping * self.velocity;
                self.velocity += accel * h;
                self.shown_h += self.velocity * h;
            }
            if (self.shown_h - target).abs() < 0.3 && self.velocity.abs() < 4. {
                self.shown_h = target;
                self.velocity = 0.;
            } else {
                animating = true;
            }
            self.shown_h = self.shown_h.clamp(0., MAX_H + 12.);
        }
        if animating {
            window.request_animation_frame();
        }
        Some((w, h, o))
    }
}

impl Render for Panel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.closing.is_none() && self.catcher.is_none() && !self.catcher_pending {
            let this = cx.entity().downgrade();
            cx.defer(move |cx| {
                let _ = this.update(cx, |this, cx| this.open_catcher(cx));
            });
        }
        let Some((pw, ph, opacity)) = self.progress(window) else {
            window.on_next_frame(|window, _| window.remove_window());
            return div().into_any_element();
        };
        let t = cx.global::<Theme>().clone();
        let popup_w = W + FILLET;
        // Cuerpo: de x0 al borde derecho (x1). Nace con el ancho de la bandeja.
        let x1 = popup_w;
        let x0 = lerp(x1 - self.place.start_w, x1 - W, pw);
        let h = (self.shown_h * ph).max(0.);
        let fill = t.bar_bg();
        let entity = cx.entity().downgrade();

        self.nav.borrow_mut().clear();
        let content = self.content(&t, cx);
        // Al entrar en una vista con el teclado, seleccionar su primer elemento.
        if self.keyboard && self.sel.is_none() && self.password.is_none() {
            self.sel = self.first_primary();
            cx.notify();
        }

        div()
            .size_full()
            // Clic en la zona transparente del popup = clic fuera.
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| this.close(cx)))
            // Arrastre de los deslizadores (en toda la ventana, para no perderlo).
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                if let Some((s, _)) = this.drag {
                    if ev.pressed_button == Some(MouseButton::Left) {
                        this.slide(s, ev.position.x, cx);
                    } else {
                        this.drag = None;
                        cx.notify();
                    }
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| {
                this.drag = None;
                cx.notify();
            }))
            .font_family(crate::bar::FONT)
            .text_size(px(12.))
            .font_weight(FontWeight::BOLD)
            .text_color(t.fg)
            .whitespace_nowrap()
            // Forma líquida: esquina cóncava con la barra (arriba a la izquierda) y con
            // el borde de la pantalla (abajo a la derecha).
            .child(
                canvas(
                    |_, _, _| (),
                    move |b, _, window, _| {
                        if h < 0.5 {
                            return;
                        }
                        let o = b.origin;
                        let p = |x: f32, y: f32| point(o.x + px(x), o.y + px(y));
                        let f = FILLET.min(h).min((x1 - x0) / 2.);
                        let r = RADIUS.min(h / 2.).min((x1 - x0) / 2.);
                        let mut path = PathBuilder::fill();
                        path.move_to(p(x0 - f, 0.));
                        path.curve_to(p(x0, f), p(x0, 0.));
                        path.line_to(p(x0, h - r));
                        path.curve_to(p(x0 + r, h), p(x0, h));
                        path.line_to(p(x1 - f, h));
                        path.curve_to(p(x1, h + f), p(x1, h));
                        path.line_to(p(x1, 0.));
                        path.close();
                        if let Ok(path) = path.build() {
                            window.paint_path(path, fill);
                        }
                    },
                )
                .absolute()
                .size_full(),
            )
            // Contenido, recortado a la forma mientras crece; aparece al final.
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(px(x1 - W))
                    .w(px(W))
                    .h(px(h))
                    .overflow_hidden()
                    .opacity(opacity * self.content_fx.0)
                    // Los clics dentro del cuerpo no cierran el panel; con el ratón se
                    // deja de ver el anillo del teclado.
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            if this.keyboard {
                                this.keyboard = false;
                                cx.notify();
                            }
                        }),
                    )
                    .child(
                        div().relative().left(px(self.content_fx.1)).child(content).child(
                            canvas(
                                move |b, _, cx| {
                                    let ch = f32::from(b.size.height);
                                    let _ = entity.update(cx, |this, cx| {
                                        let first = this.content_h.is_none();
                                        if this.content_h.is_none_or(|h| (h - ch).abs() > 0.5) {
                                            this.content_h = Some(ch);
                                            if first {
                                                this.shown_h = ch.min(MAX_H);
                                            }
                                            cx.notify();
                                        }
                                    });
                                },
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .size_full(),
                        ),
                    ),
            )
            .into_any_element()
    }
}

// ---------------------------------------------------------------- Piezas

fn surface(t: &Theme) -> Hsla {
    Hsla { a: 0.07, ..t.fg }
}

fn switch(on: bool, t: &Theme) -> impl IntoElement {
    div()
        .w(px(30.))
        .h(px(16.))
        .flex_none()
        .rounded_full()
        .p(px(2.))
        .flex()
        .when(on, |d| d.justify_end())
        .bg(if on { t.accent } else { Hsla { a: 0.35, ..t.gray } })
        .child(div().size(px(12.)).rounded_full().bg(if on { t.bg } else { t.fg }))
}

/// Manejador de clic a partir de una acción.
fn on_click(a: &Act, cx: &mut Context<Panel>) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let a = a.clone();
    cx.listener(move |this, _: &ClickEvent, _, cx| a(this, cx))
}

const TILE_W: f32 = (W - 2. * PAD - 2. * 8.) / 3.;

fn wifi_icon(signal: u32) -> &'static str {
    ["\u{F092F}", "\u{F091F}", "\u{F0922}", "\u{F0925}", "\u{F0928}"][level(signal, 5)]
}

/// Icono por tipo de dispositivo.
fn bt_icon(kind: &str, connected: bool) -> &'static str {
    if connected {
        return "\u{F00B1}";
    }
    match kind {
        "audio-headset" | "audio-headphones" => "\u{F02CB}",
        "audio-card" => "\u{F04C3}",
        "input-keyboard" => "\u{F030C}",
        "input-mouse" => "\u{F037D}",
        "input-gaming" => "\u{F02B4}",
        "phone" => "\u{F03F2}",
        "computer" => "\u{F07C0}",
        _ => "\u{F00AF}",
    }
}

impl Panel {
    /// Botón redondo pequeño (atrás, apagado, pin, olvidar...).
    fn button(
        &self,
        id: impl Into<gpui::ElementId>,
        glyph: &'static str,
        color: Hsla,
        t: &Theme,
        a: Act,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let hover = Hsla { a: 0.12, ..t.fg };
        let el = div()
            .id(id)
            .size(px(26.))
            .flex_none()
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(14.))
            .text_color(color)
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .on_click(on_click(&a, cx))
            .child(glyph);
        self.nav(el, Ring::Full, Some(a), None, false, t).flex_none()
    }

    /// Mosaico: zona principal (activa/desactiva) y, si tiene lista, flecha ›.
    #[allow(clippy::too_many_arguments)]
    fn tile(
        &self,
        id: &'static str,
        glyph: &'static str,
        label: &'static str,
        sub: SharedString,
        on: bool,
        t: &Theme,
        main: Act,
        more: Option<Act>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let (bg, fg) = if on { (t.accent, t.bg) } else { (surface(t), t.fg) };
        let hover = if on {
            Hsla { l: (t.accent.l + 0.06).min(1.), ..t.accent }
        } else {
            Hsla { a: 0.12, ..t.fg }
        };
        let sub_color = if on { Hsla { a: 0.75, ..t.bg } } else { t.gray };
        // overflow_hidden recorta en rectángulo, no con las esquinas redondeadas: cada
        // zona lleva su propio redondeo para que el fondo de hover no las tape.
        let has_more = more.is_some();
        let zone = div()
            .id(id)
            .size_full()
            .flex()
            .flex_col()
            .justify_between()
            .p(px(9.))
            .map(|d| if has_more { d.rounded_l(px(10.)) } else { d.rounded(px(10.)) })
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .on_click(on_click(&main, cx))
            .child(div().text_size(px(16.)).child(glyph))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(label)
                    .child(div().text_size(px(10.)).text_color(sub_color).overflow_hidden().child(sub)),
            );
        let ring = if has_more { Ring::Left(10.) } else { Ring::All(10.) };
        div()
            .w(px(TILE_W))
            .h(px(72.))
            .flex()
            .rounded(px(10.))
            .bg(bg)
            .text_color(fg)
            .overflow_hidden()
            .child(self.nav(zone, ring, Some(main), None, true, t).flex_1())
            .when_some(more, |d, more| {
                let chevron = div()
                    .id((id, 1usize))
                    .w(px(20.))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .border_l_1()
                    .border_color(Hsla { a: 0.15, ..fg })
                    .rounded_r(px(10.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .on_click(on_click(&more, cx))
                    .child("\u{F0142}");
                d.child(self.nav(chevron, Ring::Right(10.), Some(more), None, false, t))
            })
    }

    /// Interruptor navegable.
    fn toggle(&self, id: &'static str, on: bool, t: &Theme, a: Act, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let el = div().id(id).p(px(3.)).cursor_pointer().on_click(on_click(&a, cx)).child(switch(on, t));
        self.nav(el, Ring::Full, Some(a), None, false, t)
    }
}

// ---------------------------------------------------------------- Vistas

impl Panel {
    fn content(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        match self.view {
            View::Main => self.main_view(t, cx).into_any_element(),
            View::Wifi => self.wifi_view(t, cx).into_any_element(),
            View::Bluetooth => self.bt_view(t, cx).into_any_element(),
        }
    }

    fn main_view(&self, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let d = &self.data;
        let s = cx.global::<Shared>();
        let vol = s.vol.read(cx).pct;
        let bat = s.bat.read(cx).state.clone();
        let cpu = s.cpu.read(cx).pct;
        let (mem_pct, mem_gib) = s.mem.read(cx).used;
        let loaded = d.loaded;
        let wait = move |v: SharedString| if loaded { v } else { "…".into() };

        // Mosaicos.
        let connected = d.devs.iter().filter(|x| x.connected).count();
        let tiles = div()
            .flex()
            .flex_wrap()
            .gap(px(8.))
            .child(self.tile(
                "t-wifi",
                "\u{F05A9}",
                "Wi-Fi",
                wait(if d.wifi_on { d.wifi_state.clone() } else { "Off".into() }),
                d.wifi_on,
                t,
                act(|this, cx| {
                    this.data.wifi_on = !this.data.wifi_on;
                    this.simple(Action::WifiToggle, None, cx);
                }),
                Some(act(|this, cx| this.set_view(View::Wifi, cx))),
                cx,
            ))
            .child(self.tile(
                "t-bt",
                "\u{F00AF}",
                "Bluetooth",
                wait(match (d.bt_on, connected) {
                    (false, _) => "Off".into(),
                    (true, 0) => "On".into(),
                    (true, n) => format!("{n} connected").into(),
                }),
                d.bt_on,
                t,
                act(|this, cx| {
                    this.data.bt_on = !this.data.bt_on;
                    this.simple(Action::BtToggle, None, cx);
                }),
                Some(act(|this, cx| this.set_view(View::Bluetooth, cx))),
                cx,
            ))
            .child(self.tile(
                "t-dnd",
                "\u{F009B}",
                "Focus",
                if d.dnd { "Do not disturb".into() } else { "Off".into() },
                d.dnd,
                t,
                act(|this, cx| {
                    this.data.dnd = !this.data.dnd;
                    run("makoctl mode -t do-not-disturb");
                    cx.notify();
                }),
                None,
                cx,
            ))
            .child(self.tile(
                "t-theme",
                "\u{F0E09}",
                "Theme",
                if d.theme_auto { "From wallpaper".into() } else { "Aura".into() },
                d.theme_auto,
                t,
                act(|this, cx| {
                    this.data.theme_auto = !this.data.theme_auto;
                    run("~/.config/scripts/theme.py toggle");
                    cx.notify();
                }),
                None,
                cx,
            ))
            .child(self.tile(
                "t-mic",
                if d.mic_muted { "\u{F036D}" } else { "\u{F036C}" },
                "Microphone",
                if d.mic_muted { "Muted".into() } else { "On".into() },
                !d.mic_muted,
                t,
                act(|this, cx| {
                    this.data.mic_muted = !this.data.mic_muted;
                    run("wpctl set-mute @DEFAULT_AUDIO_SOURCE@ toggle");
                    cx.notify();
                }),
                None,
                cx,
            ))
            .child(self.tile(
                "t-shot",
                "\u{F0104}",
                "Screenshot",
                "Region".into(),
                false,
                t,
                act(|this, cx| {
                    // Que el panel no salga en la captura.
                    this.close(cx);
                    run("sleep 0.4; ~/.config/scripts/screenshot-region.sh");
                }),
                None,
                cx,
            ));

        // Deslizadores.
        let vol_value = match self.drag {
            Some((Slider::Volume, v)) => Some(v),
            _ => vol,
        };
        let bri_value = match self.drag {
            Some((Slider::Brightness, v)) => Some(v),
            _ => d.brightness,
        };
        let sliders = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(self.slider(
                Slider::Volume,
                volume_icon(vol_value),
                vol_value.unwrap_or(0),
                vol_value.is_none(),
                t,
                cx,
            ))
            .when_some(bri_value, |c, b| {
                c.child(self.slider(Slider::Brightness, "\u{F00DF}", b, false, t, cx))
            });

        // Estadísticas (fijables en la barra). La batería, con forma de pila.
        let charging = bat.as_ref().is_some_and(|b| b.status == "Charging");
        let mut stats: Vec<(Stat, &str, String, AnyElement)> = vec![
            (
                Stat::Cpu,
                "CPU",
                format!("{cpu}%"),
                ring_sized(cpu, t.ramp_color(&t.cpu, level(cpu, 11)), 28., 3.5).into_any_element(),
            ),
            (
                Stat::Mem,
                "Memory",
                format!("{mem_gib:.1} GB"),
                ring_sized(mem_pct, t.ramp_color(&t.mem, level(mem_pct, 11)), 28., 3.5).into_any_element(),
            ),
        ];
        if let Some(b) = &bat {
            stats.push((
                Stat::Bat,
                "Battery",
                format!("{}%", b.capacity),
                battery(b.capacity, charging, t.ramp_color(&t.bat, level(b.capacity, 11)), t.fg, 14.)
                    .into_any_element(),
            ));
        }
        stats.push((
            Stat::Vol,
            "Volume",
            vol.map(|v| format!("{v}%")).unwrap_or_else(|| "Muted".into()),
            ring_sized(vol.unwrap_or(0), t.accent, 28., 3.5).into_any_element(),
        ));
        let card_w = (W - 2. * PAD - 8.) / 2.;
        let mut cards = div().flex().flex_wrap().gap(px(8.));
        for (stat, name, value, gauge) in stats {
            let pinned = Pins::is_pinned(cx, stat);
            cards = cards.child(
                div()
                    .w(px(card_w))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .p(px(10.))
                    .rounded(px(10.))
                    .bg(surface(t))
                    .child(div().w(px(32.)).h(px(28.)).flex().items_center().justify_center().child(gauge))
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .child(div().text_size(px(10.)).text_color(t.gray).child(name))
                            .child(value),
                    )
                    .child(self.button(
                        ("pin", stat as usize),
                        if pinned { "\u{F0403}" } else { "\u{F0931}" },
                        if pinned { t.accent } else { t.gray },
                        t,
                        act(move |_, cx| Pins::toggle(cx, stat)),
                        cx,
                    )),
            );
        }

        // Pie: batería y apagado.
        let footer = div()
            .flex()
            .items_center()
            .justify_between()
            .pt(px(10.))
            .border_t_1()
            .border_color(t.border())
            .child(div().flex().items_center().gap(px(6.)).when_some(bat.clone(), |d, b| {
                d.child(div().text_size(px(14.)).child(battery_icon(b.capacity, charging)))
                    .child(format!("{}%", b.capacity))
                    .child(div().text_color(t.gray).child(b.status.clone()))
            }))
            .child(self.button(
                "power",
                "\u{F0425}",
                t.fg,
                t,
                act(|this, cx| {
                    this.close(cx);
                    run("walker -m menus:power");
                }),
                cx,
            ));

        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .p(px(PAD))
            .child(tiles)
            .child(sliders)
            .child(cards)
            .child(footer)
    }

    fn slider(
        &self,
        kind: Slider,
        glyph: &'static str,
        value: u32,
        muted: bool,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let track = match kind {
            Slider::Volume => self.tracks.0.clone(),
            Slider::Brightness => self.tracks.1.clone(),
        };
        let frac = value.min(100) as f32 / 100.;
        let color = if muted { t.gray } else { t.accent };
        // Volumen: el icono (y Enter sobre la barra) silencia.
        let mute = (kind == Slider::Volume).then(|| act(|_, _| run("wpctl set-mute @DEFAULT_AUDIO_SINK@ toggle")));
        let bar = div()
            .id(("slider", kind as usize))
            .w_full()
            .h(px(20.))
            .px(px(4.))
            .flex()
            .items_center()
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.keyboard = false;
                    this.sent = None;
                    this.slide(kind, ev.position.x, cx);
                }),
            )
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(px(4.))
                    .rounded_full()
                    .bg(Hsla { a: 0.25, ..t.gray })
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .top_0()
                            .h_full()
                            .w(gpui::relative(frac))
                            .rounded_full()
                            .bg(color),
                    )
                    // Botón del deslizador.
                    .child(
                        div()
                            .absolute()
                            .top(px(-5.))
                            .left(gpui::relative(frac))
                            .ml(px(-7.))
                            .size(px(14.))
                            .rounded_full()
                            .bg(color)
                            .border_2()
                            .border_color(t.bg),
                    )
                    .child(canvas(move |b, _, _| track.set(b), |_, _, _, _| {}).absolute().size_full()),
            );
        let icon = match mute.clone() {
            Some(a) => self.button(("slider-icon", kind as usize), glyph, t.fg, t, a, cx),
            None => div().size(px(26.)).flex().items_center().justify_center().text_size(px(14.)).child(glyph),
        };
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(icon)
            .child(self.nav(bar, Ring::All(10.), mute, Some(kind), false, t).flex_1())
            .child(div().w(px(34.)).flex().justify_end().text_color(t.gray).child(format!("{value}%")))
    }

    /// Cabecera de las vistas de lista: atrás, título, buscar y encendido.
    #[allow(clippy::too_many_arguments)]
    fn sub_header(
        &self,
        title: &'static str,
        on: bool,
        scanning: bool,
        t: &Theme,
        on_scan: Act,
        on_toggle: Act,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let back = self.button("back", "\u{F0141}", t.fg, t, act(|this, cx| this.set_view(View::Main, cx)), cx);
        let scan = on.then(|| self.button("scan", "\u{F0450}", if scanning { t.accent } else { t.fg }, t, on_scan, cx));
        let toggle = self.toggle("sub-toggle", on, t, on_toggle, cx);
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .mb(px(6.))
            .child(back)
            .child(div().flex_1().text_size(px(14.)).child(title))
            .children(scan)
            .child(div().ml(px(2.)).child(toggle))
    }

    /// Fila de lista con acción principal y, opcionalmente, "olvidar".
    #[allow(clippy::too_many_arguments)]
    fn item(
        &self,
        id: (&'static str, usize),
        glyph: &'static str,
        name: SharedString,
        detail: SharedString,
        active: bool,
        busy: bool,
        t: &Theme,
        main: Act,
        forget: Option<Act>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let hover = Hsla { a: 0.08, ..t.fg };
        let row = div()
            .id(id)
            .w_full()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(8.))
            .py(px(6.))
            .rounded(px(8.))
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .when(active, |d| d.text_color(t.accent))
            .on_click(on_click(&main, cx))
            .child(div().w(px(16.)).child(glyph))
            .child(div().flex_1().overflow_hidden().child(name))
            .child(
                div()
                    .text_size(px(10.))
                    .text_color(t.gray)
                    .child(if busy { "…".into() } else { detail }),
            );
        let row = self.nav(row, Ring::All(8.), Some(main), None, true, t).flex_1();
        let forget = forget.map(|f| self.button((id.0, id.1 + 10_000), "\u{F0A7A}", t.gray, t, f, cx));
        div().flex().items_center().gap(px(2.)).child(row).children(forget)
    }

    fn password_box(&self, pw: &Password, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let shown: String = if pw.reveal { pw.text.clone() } else { "•".repeat(pw.text.chars().count()) };
        let can_submit = !pw.text.is_empty();
        let reveal = self.button(
            "pw-reveal",
            if pw.reveal { "\u{F0209}" } else { "\u{F0208}" },
            t.gray,
            t,
            act(|this, cx| {
                if let Some(p) = &mut this.password {
                    p.reveal = !p.reveal;
                }
                cx.notify();
            }),
            cx,
        );
        let ok = self.button(
            "pw-ok",
            "\u{F012C}",
            if can_submit { t.accent } else { t.gray },
            t,
            act(|this, cx| this.submit_password(cx)),
            cx,
        );
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .mx(px(8.))
            .mb(px(6.))
            .p(px(10.))
            .rounded(px(8.))
            .bg(surface(t))
            .child(
                div()
                    .text_size(px(10.))
                    .text_color(if pw.failed { t.red } else { t.gray })
                    .child(if pw.failed {
                        SharedString::from(format!("Wrong password for {}", pw.name))
                    } else {
                        SharedString::from(format!("Password for {}", pw.name))
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex_1()
                            .h(px(26.))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .rounded(px(6.))
                            .border_1()
                            .border_color(if pw.failed { t.red } else { t.accent })
                            .overflow_hidden()
                            .child(shown)
                            // Cursor.
                            .child(div().w(px(1.5)).h(px(14.)).ml(px(1.)).bg(t.accent)),
                    )
                    .child(reveal)
                    .child(ok),
            )
    }

    fn wifi_view(&self, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let d = &self.data;
        let scanning = self.busy.as_deref() == Some("wifi-scan");
        let header = self.sub_header(
            "Wi-Fi",
            d.wifi_on,
            scanning,
            t,
            act(|this, cx| this.simple(Action::WifiScan, Some("wifi-scan".into()), cx)),
            act(|this, cx| {
                this.data.wifi_on = !this.data.wifi_on;
                this.simple(Action::WifiToggle, None, cx);
            }),
            cx,
        );
        let password = self.password.as_ref().filter(|_| d.wifi_on).map(|pw| self.password_box(pw, t, cx));
        let mut list = div().flex().flex_col();
        if d.wifi_on {
            for (i, n) in d.nets.iter().enumerate() {
                let state = if n.connected { "Connected" } else if n.known { "Saved" } else { "New" };
                let lock = if n.secure { "\u{F033E} " } else { "" };
                let detail: SharedString = format!("{state} · {lock}{}%", n.signal).into();
                let busy = self.busy.as_deref() == Some(&format!("net:{}", n.path));
                let net = n.clone();
                let forget = n.known.then(|| {
                    let path = n.path.clone();
                    act(move |this, cx| {
                        this.simple(Action::WifiForget { path: path.clone() }, Some(format!("net:{path}")), cx)
                    })
                });
                list = list.child(self.item(
                    ("net", i),
                    wifi_icon(n.signal),
                    n.name.clone(),
                    detail,
                    n.connected,
                    busy,
                    t,
                    act(move |this, cx| this.click_network(&net, cx)),
                    forget,
                    cx,
                ));
            }
        }
        // Ethernet (systemd-networkd).
        let ethernet = d.ethernet.clone().map(|(state, on)| {
            let toggle = self.toggle(
                "eth-toggle",
                on,
                t,
                act(|this, cx| this.simple(Action::EthernetToggle, Some("eth".into()), cx)),
                cx,
            );
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .mt(px(8.))
                .pt(px(10.))
                .px(px(8.))
                .border_t_1()
                .border_color(t.border())
                .child(div().w(px(16.)).child(if on { "\u{F0200}" } else { "\u{F0201}" }))
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .child("Ethernet")
                        .child(div().text_size(px(10.)).text_color(t.gray).child(state)),
                )
                .child(toggle)
        });
        div()
            .flex()
            .flex_col()
            .p(px(PAD))
            .child(header)
            .when(!d.loaded, |c| c.child(div().px(px(8.)).py(px(6.)).text_color(t.gray).child("Loading…")))
            .when(d.loaded && !d.wifi_on, |c| {
                c.child(div().px(px(8.)).py(px(6.)).text_color(t.gray).child("Wi-Fi is off"))
            })
            .when(d.loaded && d.wifi_on && d.nets.is_empty(), |c| {
                c.child(div().px(px(8.)).py(px(6.)).text_color(t.gray).child("No networks"))
            })
            // Bajo la cabecera: posición fija aunque la lista se reordene.
            .children(password)
            .child(list)
            .children(ethernet)
    }

    fn bt_view(&self, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let d = &self.data;
        let scanning = d.bt_scanning || self.busy.as_deref() == Some("bt-scan");
        let header = self.sub_header(
            "Bluetooth",
            d.bt_on,
            scanning,
            t,
            act(|this, cx| this.simple(Action::BtScan, Some("bt-scan".into()), cx)),
            act(|this, cx| {
                this.data.bt_on = !this.data.bt_on;
                this.simple(Action::BtToggle, None, cx);
            }),
            cx,
        );
        let mut rows = Vec::new();
        if d.bt_on {
            for (i, dev) in d.devs.iter().enumerate() {
                let state = if dev.connected { "Connected" } else if dev.paired { "Paired" } else { "New" };
                let busy = self.busy.as_deref() == Some(&format!("bt:{}", dev.path));
                let (path, connected) = (dev.path.clone(), dev.connected);
                let forget = dev.paired.then(|| {
                    let path = dev.path.clone();
                    act(move |this, cx| {
                        this.simple(Action::BtForget { path: path.clone() }, Some(format!("bt:{path}")), cx)
                    })
                });
                rows.push(self.item(
                    ("bt", i),
                    bt_icon(&dev.kind, dev.connected),
                    dev.name.clone(),
                    format!("{state} · {}", dev.mac).into(),
                    dev.connected,
                    busy,
                    t,
                    act(move |this, cx| {
                        let path = path.clone();
                        let busy = Some(format!("bt:{path}"));
                        let action = if connected { Action::BtDisconnect { path } } else { Action::BtConnect { path } };
                        this.simple(action, busy, cx)
                    }),
                    forget,
                    cx,
                ));
            }
        }
        div()
            .flex()
            .flex_col()
            .p(px(PAD))
            .child(header)
            .when(!d.loaded, |c| c.child(div().px(px(8.)).py(px(6.)).text_color(t.gray).child("Loading…")))
            .when(d.loaded && !d.bt_on, |c| {
                c.child(div().px(px(8.)).py(px(6.)).text_color(t.gray).child("Bluetooth is off"))
            })
            .when(d.bt_on && scanning, |c| {
                c.child(div().px(px(8.)).pb(px(4.)).text_size(px(10.)).text_color(t.accent).child("Scanning… (15 s)"))
            })
            .when(d.loaded && d.bt_on && rows.is_empty(), |c| {
                c.child(div().px(px(8.)).py(px(6.)).text_color(t.gray).child("No devices"))
            })
            .children(rows)
    }
}

// ---------------------------------------------------------------- Capa de teclado

/// Capa transparente de pantalla completa con teclado exclusivo: pasa las teclas al
/// panel y un clic en ella (fuera del panel) lo cierra.
struct Catcher {
    panel: WeakEntity<Panel>,
    focus: FocusHandle,
}

impl Catcher {
    fn new(panel: WeakEntity<Panel>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Catcher { panel, focus }
    }
}

impl Render for Catcher {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (keys, clicks) = (self.panel.clone(), self.panel.clone());
        div()
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(move |ev: &KeyDownEvent, _, cx| {
                let _ = keys.update(cx, |p, cx| p.on_key(ev, cx));
            })
            .on_any_mouse_down(move |_, _, cx| {
                let _ = clicks.update(cx, |p, cx| p.close(cx));
                cx.defer(crate::popup::close_all);
            })
    }
}

// ---------------------------------------------------------------- Apertura

/// Abre el panel en la esquina superior derecha; `tray` es el rectángulo de la bandeja
/// en la ventana de la barra (de su ancho nace la animación).
pub fn open(
    parent: AnyWindowHandle,
    tray: Bounds<Pixels>,
    bar: gpui::Size<Pixels>,
    view: View,
    cx: &mut App,
) -> gpui::Task<anyhow::Result<AnyWindowHandle>> {
    let popup_w = W + FILLET;
    let x = f32::from(bar.width) - popup_w;
    let start_w = f32::from(tray.size.width).clamp(20., W);
    let place = Placement { parent, x, start_w, bar };
    let (bar_w, bar_h) = (f32::from(place.bar.width), f32::from(place.bar.height));
    let task = cx.open_window(
        WindowOptions {
            titlebar: None,
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: point(px(0.), px(0.)),
                size: size(px(W + FILLET), px(MAX_H + FILLET)),
            })),
            focus: false,
            app_id: Some("gpui-shell".to_string()),
            window_background: WindowBackgroundAppearance::Transparent,
            kind: WindowKind::AnchoredPopup(PopupOptions {
                parent: place.parent,
                // Toda la barra; el popup se coloca a mano con `offset` desde su esquina
                // inferior izquierda, 1px hacia arriba para tapar el borde de la barra.
                anchor_rect: Bounds {
                    origin: point(px(0.), px(0.)),
                    size: size(px(bar_w), px(bar_h)),
                },
                anchor: PopupAnchor::BottomLeft,
                gravity: PopupGravity::BottomRight,
                constraint_adjustment: PopupConstraintAdjustment::empty(),
                offset: point(px(place.x), px(-1.)),
                // Sin grab: el teclado y los clics de fuera los recoge `Catcher`.
                grab: false,
            }),
            ..Default::default()
        },
        move |_, cx| cx.new(|cx| Panel::new(place, view, cx)),
    );
    cx.spawn(async move |_| Ok(task.await?.into()))
}
