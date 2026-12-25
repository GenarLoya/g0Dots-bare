//! Panel de control "líquido" al estilo de la configuración rápida de Windows 11.
//!
//! Sale de la esquina superior derecha: pegado a la barra y al borde derecho de la
//! pantalla, con esquinas cóncavas en las dos uniones. Nace con el ancho de la bandeja
//! y se estira hacia la izquierda y hacia abajo con un rebote elástico; al cerrarse se
//! recoge en la esquina. Al cambiar de vista la altura se ajusta con suavidad.
//!
//! Vista principal: mosaicos (Wi-Fi, Bluetooth, No molestar, tema, micrófono,
//! captura), deslizadores de volumen y brillo, estadísticas fijables en la barra y pie
//! con la batería y el apagado. Wi-Fi y Bluetooth tienen su propia vista con todo lo
//! que hacían los antiguos menús de Walker: conectar (con contraseña en el propio
//! panel), desconectar, olvidar, buscar y, en Wi-Fi, el ethernet.
//!
//! Wi-Fi y Bluetooth: backend en Rust por D-Bus (net.rs), siempre al día, así que el
//! panel abre con los datos ya listos.
//!
//! Grab: abierto con un clic, el popup toma el ratón y el teclado (el compositor lo
//! cierra al hacer clic fuera). Abierto con un atajo (`gpui-shell panel …`) no puede:
//! el compositor solo concede el grab con una pulsación reciente. Si entonces hace
//! falta el teclado (contraseña), el panel se recrea al instante con grab usando el
//! clic que lo pidió.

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
    Render, SharedString, Window, WindowBackgroundAppearance, WindowBounds, WindowKind,
    WeakEntity, WindowOptions, canvas, div, layer_shell::*, point, popup::*, prelude::*, px, size,
};
use std::{
    cell::Cell,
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

/// Dónde está el panel (para poder recrearlo idéntico).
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

/// Cómo arranca un panel recreado a partir de otro (ver `Panel::new`).
#[derive(Clone, Copy, PartialEq)]
enum Reborn {
    /// Copia sin grab que solo hace la animación de cierre.
    Ghost,
    /// Copia ya abierta (sin animación): con grab para el teclado o sin él para la
    /// capa de la contraseña.
    Open,
}

#[derive(Clone)]
struct Snapshot {
    data: Data,
    view: View,
    shown_h: f32,
    password: Option<Password>,
    mode: Reborn,
}

type Track = Rc<Cell<Bounds<Pixels>>>;

pub struct Panel {
    place: Placement,
    /// El popup tiene grab (ratón y teclado).
    grabbed: bool,
    data: Data,
    view: View,
    opened: Instant,
    closing: Option<Instant>,
    /// Altura natural del contenido (medida tras el layout) y la que se dibuja, que la
    /// persigue con suavidad.
    content_h: Option<f32>,
    shown_h: f32,
    /// Deslizador que se está arrastrando, su valor local y el último enviado.
    drag: Option<(Slider, u32)>,
    sent: Option<u32>,
    tracks: (Track, Track),
    /// Acción en curso ("net:<path>", "bt:<mac>", "wifi-scan"...): su fila muestra "…".
    busy: Option<String>,
    password: Option<Password>,
    /// Se está recreando (regrab): al liberarse no debe abrir una copia fantasma.
    replaced: bool,
    /// Capa invisible que recoge el teclado de la contraseña.
    input: Option<AnyWindowHandle>,
    input_pending: bool,
    focus: FocusHandle,
}

impl Panel {
    /// `reborn`: el panel sustituye a otro. `Ghost`: copia sin grab que solo hace la
    /// animación de cierre (con grab, el compositor cierra el popup él mismo al hacer
    /// clic fuera y gpui lo destruye al instante, sin dar tiempo a animar). `Regrab`:
    /// copia con grab ya abierta.
    fn new(
        place: Placement,
        grab: bool,
        view: View,
        reborn: Option<Snapshot>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        let tracks = (Rc::new(Cell::new(Bounds::default())), Rc::new(Cell::new(Bounds::default())));
        let now = Instant::now();
        let long_ago = now.checked_sub(Duration::from_secs(10)).unwrap_or(now);
        let mut panel = Panel {
            place,
            grabbed: grab,
            data: Data::default(),
            view,
            opened: now,
            closing: None,
            content_h: None,
            shown_h: 0.,
            drag: None,
            sent: None,
            tracks,
            busy: None,
            password: None,
            replaced: false,
            input: None,
            input_pending: false,
            focus,
        };
        if let Some(s) = reborn {
            panel.data = s.data;
            panel.view = s.view;
            panel.content_h = Some(s.shown_h);
            panel.shown_h = s.shown_h;
            panel.password = s.password;
            panel.opened = long_ago;
            if s.mode == Reborn::Ghost {
                panel.closing = Some(now);
                return panel;
            }
        }
        // Wi-Fi y Bluetooth: ya los tiene el backend (sin espera al abrir).
        let net = cx.global::<NetEntity>().0.clone();
        panel.data.set_net(&net.read(cx).state);
        cx.observe(&net, |this: &mut Self, net, cx| {
            this.data.set_net(&net.read(cx).state);
            cx.notify();
        })
        .detach();
        panel.data.set_local(read_local());
        // Depuración: GPUI_SHELL_DEBUG_PASSWORD=<red> abre su contraseña (sin clics).
        if let Ok(name) = std::env::var("GPUI_SHELL_DEBUG_PASSWORD") {
            if let Some(n) = panel.data.nets.iter().find(|n| n.name.as_ref() == name) {
                panel.password = Some(Password { path: n.path.clone(), name: n.name.clone(), ..Default::default() });
            }
        }
        poll(cx, "panel", Duration::from_secs(2), read_local, |this: &mut Self, l, cx| {
            this.data.set_local(l);
            cx.notify();
        });
        // Volumen, batería y estadísticas en vivo (los mismos datos que la barra).
        let s = cx.global::<Shared>();
        let (vol, bat, cpu, mem) = (s.vol.clone(), s.bat.clone(), s.cpu.clone(), s.mem.clone());
        cx.observe(&vol, |_, _, cx| cx.notify()).detach();
        cx.observe(&bat, |_, _, cx| cx.notify()).detach();
        cx.observe(&cpu, |_, _, cx| cx.notify()).detach();
        cx.observe(&mem, |_, _, cx| cx.notify()).detach();
        cx.on_release(|this: &mut Self, cx| {
            if let Some(h) = this.input.take() {
                cx.defer(move |cx| {
                    let _ = h.update(cx, |_, window, _| window.remove_window());
                });
            }
            if this.closing.is_none() && !this.replaced {
                let place = this.place.clone();
                let snap = this.snapshot(Reborn::Ghost);
                cx.defer(move |cx| open_at(place, false, View::Main, Some(snap), cx).detach());
            }
        })
        .detach();
        window.focus(&panel.focus, cx);
        panel
    }

    fn snapshot(&self, mode: Reborn) -> Snapshot {
        Snapshot {
            data: self.data.clone(),
            view: self.view,
            shown_h: self.shown_h,
            password: self.password.clone(),
            mode,
        }
    }

    /// Empieza la animación de cierre; la ventana se elimina al terminar.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        if self.closing.is_none() {
            self.closing = Some(Instant::now());
            cx.notify();
        }
    }

    pub fn view(&self) -> View {
        self.view
    }

    pub fn set_view(&mut self, view: View, cx: &mut Context<Self>) {
        self.view = view;
        self.password = None;
        cx.notify();
    }

    /// Se recrea con grab (usando la pulsación actual) para recibir el teclado y que un
    /// clic fuera lo cierre.
    fn regrab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reborn(true, window, cx);
    }

    /// Se recrea igual, ya abierto, con o sin grab.
    fn reborn(&mut self, grab: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.grabbed == grab || self.replaced || self.closing.is_some() {
            return;
        }
        self.replaced = true;
        let (place, snap) = (self.place.clone(), self.snapshot(Reborn::Open));
        let task = open_at(place, grab, self.view, Some(snap), cx);
        cx.spawn(async move |_, cx| {
            if let Ok(handle) = task.await {
                cx.update(|cx| crate::popup::replace_menu("panel", handle, cx));
            }
        })
        .detach();
        window.remove_window();
    }

    /// El popup de una barra sin teclado (keyboard_interactivity None, que gpui no deja
    /// cambiar) nunca recibe las teclas. Mientras se escribe la contraseña, una capa
    /// layer-shell invisible de 1 px con teclado exclusivo las recoge y se las pasa al
    /// panel, que es quien dibuja el campo.
    fn wants_input(&self) -> bool {
        self.password.is_some() && self.closing.is_none() && !self.grabbed && self.view == View::Wifi
    }

    fn open_input(&mut self, cx: &mut Context<Self>) {
        if !self.wants_input() || self.input.is_some() || self.input_pending {
            return;
        }
        self.input_pending = true;
        let panel = cx.entity().downgrade();
        let task = cx.open_window(
            WindowOptions {
                titlebar: None,
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: point(px(0.), px(0.)),
                    size: size(px(1.), px(1.)),
                })),
                app_id: Some("gpui-shell".to_string()),
                window_background: WindowBackgroundAppearance::Transparent,
                kind: WindowKind::LayerShell(LayerShellOptions {
                    namespace: "gpui-shell-input".to_string(),
                    layer: Layer::Overlay,
                    anchor: Anchor::TOP | Anchor::RIGHT,
                    exclusive_zone: None,
                    keyboard_interactivity: KeyboardInteractivity::Exclusive,
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |window, cx| cx.new(|cx| PasswordInput::new(panel, window, cx)),
        );
        cx.spawn(async move |this, cx| {
            let handle: Option<AnyWindowHandle> = task.await.ok().map(Into::into);
            let _ = this.update(cx, |this, cx| {
                this.input_pending = false;
                this.input = handle;
                cx.notify();
            });
        })
        .detach();
    }

    fn sync_input(&mut self, cx: &mut Context<Self>) {
        if self.wants_input() {
            if self.input.is_none() && !self.input_pending {
                let this = cx.entity().downgrade();
                cx.defer(move |cx| {
                    let _ = this.update(cx, |this, cx| this.open_input(cx));
                });
            }
        } else {
            if let Some(h) = self.input.take() {
                cx.defer(move |cx| {
                    let _ = h.update(cx, |_, window, _| window.remove_window());
                });
            }
        }
    }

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
    fn click_network(&mut self, net: &WifiNet, window: &mut Window, cx: &mut Context<Self>) {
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
            // El teclado lo recibe una capa aparte (ver `password_input`); el panel sin
            // grab para que esa capa no lo cierre al tomar el foco.
            self.reborn(false, window, cx);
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

    fn on_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        if let Some(pw) = &mut self.password {
            let ctrl = ev.keystroke.modifiers.control;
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
        match key {
            "escape" if self.view != View::Main => self.set_view(View::Main, cx),
            "escape" => self.close(cx),
            _ => {}
        }
    }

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
        // La altura dibujada persigue a la del contenido (cambio de vista suave).
        if let Some(target) = self.content_h.map(|h| h.min(MAX_H)) {
            if (self.shown_h - target).abs() > 0.5 {
                self.shown_h += (target - self.shown_h) * 0.25;
                animating = true;
            } else {
                self.shown_h = target;
            }
        }
        if animating {
            window.request_animation_frame();
        }
        Some((w, h, o))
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
            match slider {
                Slider::Volume => run(&format!("wpctl set-volume -l 1 @DEFAULT_AUDIO_SINK@ {pct}%")),
                Slider::Brightness => {
                    // Nunca a 0: la pantalla quedaría negra.
                    run(&format!("brightnessctl -q set {}%", pct.max(1)));
                    self.data.brightness = Some(pct.max(1));
                }
            }
        }
        cx.notify();
    }
}

impl Render for Panel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_input(cx);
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

        div()
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| this.on_key(ev, cx)))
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
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, window, cx| {
                this.drag = None;
                cx.notify();
                // Abierto por atajo (sin grab): al primer clic dentro toma el grab, para
                // tener teclado y que un clic fuera lo cierre. Después de que el clic
                // haga lo suyo.
                if !this.grabbed && this.password.is_none() {
                    let entity = cx.entity().downgrade();
                    window.defer(cx, move |window, cx| {
                        let _ = entity.update(cx, |this, cx| this.regrab(window, cx));
                    });
                }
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
                    .opacity(opacity)
                    // Los clics dentro del cuerpo no cierran el panel.
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .relative()
                            .child(self.content(&t, cx))
                            .child(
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

/// Botón redondo pequeño (atrás, apagado, pin, olvidar...).
fn round_button(
    id: impl Into<gpui::ElementId>,
    glyph: &'static str,
    color: Hsla,
    t: &Theme,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let hover = Hsla { a: 0.12, ..t.fg };
    div()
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
        .on_click(on_click)
        .child(glyph)
}

const TILE_W: f32 = (W - 2. * PAD - 2. * 8.) / 3.;

type Handler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// Mosaico: zona principal (activa/desactiva) y, si tiene lista, flecha ›.
#[allow(clippy::too_many_arguments)]
fn tile(
    id: &'static str,
    glyph: &'static str,
    label: &'static str,
    sub: SharedString,
    on: bool,
    t: &Theme,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    more: Option<Handler>,
) -> impl IntoElement {
    let (bg, fg) = if on { (t.accent, t.bg) } else { (surface(t), t.fg) };
    let hover = if on {
        Hsla { l: (t.accent.l + 0.06).min(1.), ..t.accent }
    } else {
        Hsla { a: 0.12, ..t.fg }
    };
    let sub_color = if on { Hsla { a: 0.75, ..t.bg } } else { t.gray };
    // overflow_hidden recorta en rectángulo, no con las esquinas redondeadas: cada zona
    // lleva su propio redondeo para que el fondo de hover no las tape.
    let has_more = more.is_some();
    div()
        .w(px(TILE_W))
        .h(px(72.))
        .flex()
        .rounded(px(10.))
        .bg(bg)
        .text_color(fg)
        .overflow_hidden()
        .child(
            div()
                .id(id)
                .flex_1()
                .flex()
                .flex_col()
                .justify_between()
                .p(px(9.))
                .map(|d| if has_more { d.rounded_l(px(10.)) } else { d.rounded(px(10.)) })
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .on_click(on_click)
                .child(div().text_size(px(16.)).child(glyph))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(label)
                        .child(div().text_size(px(10.)).text_color(sub_color).overflow_hidden().child(sub)),
                ),
        )
        .when_some(more, |d, more| {
            d.child(
                div()
                    .id((id, 1usize))
                    .w(px(20.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .border_l_1()
                    .border_color(Hsla { a: 0.15, ..fg })
                    .rounded_r(px(10.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .on_click(move |e, w, cx| more(e, w, cx))
                    .child("\u{F0142}"),
            )
        })
}

fn wifi_icon(signal: u32) -> &'static str {
    ["\u{F092F}", "\u{F091F}", "\u{F0922}", "\u{F0925}", "\u{F0928}"][level(signal, 5)]
}

/// Icono por tipo de dispositivo (los del antiguo menú de Walker).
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

// ---------------------------------------------------------------- Vistas

impl Panel {
    fn content(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        match self.view {
            View::Main => self.main_view(t, cx).into_any_element(),
            View::Wifi => self.wifi_view(t, cx).into_any_element(),
            View::Bluetooth => self.bt_view(t, cx).into_any_element(),
        }
    }

    fn main_view(&self, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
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
            .child(tile(
                "t-wifi",
                "\u{F05A9}",
                "Wi-Fi",
                wait(if d.wifi_on { d.wifi_state.clone() } else { "Off".into() }),
                d.wifi_on,
                t,
                cx.listener(|this, _, _, cx| {
                    this.data.wifi_on = !this.data.wifi_on;
                    this.simple(Action::WifiToggle, None, cx);
                }),
                Some(Box::new(cx.listener(|this, _, _, cx| this.set_view(View::Wifi, cx)))),
            ))
            .child(tile(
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
                cx.listener(|this, _, _, cx| {
                    this.data.bt_on = !this.data.bt_on;
                    this.simple(Action::BtToggle, None, cx);
                }),
                Some(Box::new(cx.listener(|this, _, _, cx| this.set_view(View::Bluetooth, cx)))),
            ))
            .child(tile(
                "t-dnd",
                "\u{F009B}",
                "Focus",
                if d.dnd { "Do not disturb".into() } else { "Off".into() },
                d.dnd,
                t,
                cx.listener(|this, _, _, cx| {
                    this.data.dnd = !this.data.dnd;
                    run("makoctl mode -t do-not-disturb");
                    cx.notify();
                }),
                None,
            ))
            .child(tile(
                "t-theme",
                "\u{F0E09}",
                "Theme",
                if d.theme_auto { "From wallpaper".into() } else { "Aura".into() },
                d.theme_auto,
                t,
                cx.listener(|this, _, _, cx| {
                    this.data.theme_auto = !this.data.theme_auto;
                    run("~/.config/scripts/theme.py toggle");
                    cx.notify();
                }),
                None,
            ))
            .child(tile(
                "t-mic",
                if d.mic_muted { "\u{F036D}" } else { "\u{F036C}" },
                "Microphone",
                if d.mic_muted { "Muted".into() } else { "On".into() },
                !d.mic_muted,
                t,
                cx.listener(|this, _, _, cx| {
                    this.data.mic_muted = !this.data.mic_muted;
                    run("wpctl set-mute @DEFAULT_AUDIO_SOURCE@ toggle");
                    cx.notify();
                }),
                None,
            ))
            .child(tile(
                "t-shot",
                "\u{F0104}",
                "Screenshot",
                "Region".into(),
                false,
                t,
                cx.listener(|this, _, _, cx| {
                    // Que el panel no salga en la captura.
                    this.close(cx);
                    run("sleep 0.4; ~/.config/scripts/screenshot-region.sh");
                }),
                None,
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
        let cards = div().flex().flex_wrap().gap(px(8.)).children(stats.into_iter().map(
            |(stat, name, value, gauge)| {
                let pinned = Pins::is_pinned(cx, stat);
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
                    .child(round_button(
                        ("pin", stat as usize),
                        if pinned { "\u{F0403}" } else { "\u{F0931}" },
                        if pinned { t.accent } else { t.gray },
                        t,
                        move |_, _, cx| Pins::toggle(cx, stat),
                    ))
            },
        ));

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
            .child(round_button(
                "power",
                "\u{F0425}",
                t.fg,
                t,
                cx.listener(|this, _, _, cx| {
                    this.close(cx);
                    run("walker -m menus:power");
                }),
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
    ) -> impl IntoElement {
        let track = match kind {
            Slider::Volume => self.tracks.0.clone(),
            Slider::Brightness => self.tracks.1.clone(),
        };
        let frac = value.min(100) as f32 / 100.;
        let color = if muted { t.gray } else { t.accent };
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(round_button(("slider-icon", kind as usize), glyph, t.fg, t, move |_, _, _| {
                if kind == Slider::Volume {
                    run("wpctl set-mute @DEFAULT_AUDIO_SINK@ toggle");
                }
            }))
            .child(
                div()
                    .id(("slider", kind as usize))
                    .flex_1()
                    .h(px(20.))
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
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
                            .child(
                                canvas(move |b, _, _| track.set(b), |_, _, _, _| {})
                                    .absolute()
                                    .size_full(),
                            ),
                    ),
            )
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
        cx: &mut Context<Self>,
        on_scan: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        on_toggle: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .mb(px(6.))
            .child(round_button(
                "back",
                "\u{F0141}",
                t.fg,
                t,
                cx.listener(|this, _, _, cx| this.set_view(View::Main, cx)),
            ))
            .child(div().flex_1().text_size(px(14.)).child(title))
            .when(on, |d| {
                d.child(round_button(
                    "scan",
                    "\u{F0450}",
                    if scanning { t.accent } else { t.fg },
                    t,
                    cx.listener(move |this, _, _, cx| on_scan(this, cx)),
                ))
            })
            .child(
                div()
                    .id("sub-toggle")
                    .ml(px(4.))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| on_toggle(this, cx)))
                    .child(switch(on, t)),
            )
    }

    /// Fila de lista con acción principal (clic) y, opcionalmente, "olvidar".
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
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        on_forget: Option<Handler>,
    ) -> impl IntoElement {
        let hover = Hsla { a: 0.08, ..t.fg };
        div()
            .flex()
            .items_center()
            .gap(px(2.))
            .child(
                div()
                    .id(id)
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(8.))
                    .py(px(6.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .when(active, |d| d.text_color(t.accent))
                    .on_click(on_click)
                    .child(div().w(px(16.)).child(glyph))
                    .child(div().flex_1().overflow_hidden().child(name))
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(t.gray)
                            .child(if busy { "…".into() } else { detail }),
                    ),
            )
            .when_some(on_forget, |d, f| {
                d.child(round_button((id.0, id.1 + 10_000), "\u{F0A7A}", t.gray, t, move |e, w, cx| f(e, w, cx)))
            })
    }

    fn password_box(&self, pw: &Password, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .mx(px(8.))
            .mb(px(6.))
            .rounded(px(8.))
            .bg(surface(t))
            .child(password_contents(pw, t, cx.entity().downgrade()))
    }

    fn wifi_view(&self, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let d = &self.data;
        let mut list = div().flex().flex_col();
        for (i, n) in d.nets.iter().enumerate() {
            let state = if n.connected { "Connected" } else if n.known { "Saved" } else { "New" };
            let lock = if n.secure { "\u{F033E} " } else { "" };
            let detail: SharedString = format!("{state} · {lock}{}%", n.signal).into();
            let busy = self.busy.as_deref() == Some(&format!("net:{}", n.path));
            let net = n.clone();
            let forget: Option<Handler> = n.known.then(|| {
                let path = n.path.clone();
                Box::new(cx.listener(move |this, _, _, cx| {
                    this.simple(Action::WifiForget { path: path.clone() }, Some(format!("net:{path}")), cx)
                })) as Handler
            });
            list = list.child(self.item(
                ("net", i),
                wifi_icon(n.signal),
                n.name.clone(),
                detail,
                n.connected,
                busy,
                t,
                cx.listener(move |this, _, window, cx| this.click_network(&net, window, cx)),
                forget,
            ));
        }
        let scanning = self.busy.as_deref() == Some("wifi-scan");
        div()
            .flex()
            .flex_col()
            .p(px(PAD))
            .child(self.sub_header(
                "Wi-Fi",
                d.wifi_on,
                scanning,
                t,
                cx,
                |this, cx| this.simple(Action::WifiScan, Some("wifi-scan".into()), cx),
                |this, cx| {
                    this.data.wifi_on = !this.data.wifi_on;
                    this.simple(Action::WifiToggle, None, cx);
                },
            ))
            .when(!d.loaded, |c| c.child(div().px(px(8.)).py(px(6.)).text_color(t.gray).child("Loading…")))
            .when(d.loaded && !d.wifi_on, |c| {
                c.child(div().px(px(8.)).py(px(6.)).text_color(t.gray).child("Wi-Fi is off"))
            })
            .when(d.loaded && d.wifi_on && d.nets.is_empty(), |c| {
                c.child(div().px(px(8.)).py(px(6.)).text_color(t.gray).child("No networks"))
            })
            .when_some(self.password.as_ref().filter(|_| d.wifi_on), |c, pw| c.child(self.password_box(pw, t, cx)))
            .when(d.wifi_on, |c| c.child(list))
            // Ethernet (systemd-networkd), como en el antiguo menú.
            .when_some(d.ethernet.clone(), |c, (state, on)| {
                c.child(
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
                        .child(
                            div()
                                .id("eth-toggle")
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.simple(Action::EthernetToggle, Some("eth".into()), cx)
                                }))
                                .child(switch(on, t)),
                        ),
                )
            })
    }

    fn bt_view(&self, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let d = &self.data;
        let rows: Vec<_> = d
            .devs
            .iter()
            .enumerate()
            .map(|(i, dev)| {
                let state = if dev.connected { "Connected" } else if dev.paired { "Paired" } else { "New" };
                let busy = self.busy.as_deref() == Some(&format!("bt:{}", dev.path));
                let (path, connected) = (dev.path.clone(), dev.connected);
                let forget: Option<Handler> = dev.paired.then(|| {
                    let path = dev.path.clone();
                    Box::new(cx.listener(move |this, _, _, cx| {
                        this.simple(Action::BtForget { path: path.clone() }, Some(format!("bt:{path}")), cx)
                    })) as Handler
                });
                self.item(
                    ("bt", i),
                    bt_icon(&dev.kind, dev.connected),
                    dev.name.clone(),
                    format!("{state} · {}", dev.mac).into(),
                    dev.connected,
                    busy,
                    t,
                    cx.listener(move |this, _, _, cx| {
                        let path = path.clone();
                        let busy = Some(format!("bt:{path}"));
                        let action = if connected { Action::BtDisconnect { path } } else { Action::BtConnect { path } };
                        this.simple(action, busy, cx)
                    }),
                    forget,
                )
                .into_any_element()
            })
            .collect();
        let scanning = d.bt_scanning || self.busy.as_deref() == Some("bt-scan");
        div()
            .flex()
            .flex_col()
            .p(px(PAD))
            .child(self.sub_header(
                "Bluetooth",
                d.bt_on,
                scanning,
                t,
                cx,
                |this, cx| this.simple(Action::BtScan, Some("bt-scan".into()), cx),
                |this, cx| {
                    this.data.bt_on = !this.data.bt_on;
                    this.simple(Action::BtToggle, None, cx);
                },
            ))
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
            .when(d.bt_on, |c| c.children(rows))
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
    grab: bool,
    cx: &mut App,
) -> gpui::Task<anyhow::Result<AnyWindowHandle>> {
    let popup_w = W + FILLET;
    let x = f32::from(bar.width) - popup_w;
    let start_w = f32::from(tray.size.width).clamp(20., W);
    open_at(Placement { parent, x, start_w, bar }, grab, view, None, cx)
}

fn open_at(
    place: Placement,
    grab: bool,
    view: View,
    reborn: Option<Snapshot>,
    cx: &mut App,
) -> gpui::Task<anyhow::Result<AnyWindowHandle>> {
    let (bar_w, bar_h) = (f32::from(place.bar.width), f32::from(place.bar.height));
    let task = cx.open_window(
        WindowOptions {
            titlebar: None,
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: point(px(0.), px(0.)),
                size: size(px(W + FILLET), px(MAX_H + FILLET)),
            })),
            focus: grab,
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
                grab,
            }),
            ..Default::default()
        },
        move |window, cx| cx.new(|cx| Panel::new(place, grab, view, reborn, window, cx)),
    );
    cx.spawn(async move |_| Ok(task.await?.into()))
}

// ---------------------------------------------------------------- Contraseña

/// Etiqueta, campo y botones de la contraseña.
fn password_contents(pw: &Password, t: &Theme, panel: WeakEntity<Panel>) -> impl IntoElement {
    let shown: String = if pw.reveal { pw.text.clone() } else { "•".repeat(pw.text.chars().count()) };
    let can_submit = !pw.text.is_empty();
    let (p1, p2) = (panel.clone(), panel);
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .p(px(10.))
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
                .child(round_button(
                    "pw-reveal",
                    if pw.reveal { "\u{F0209}" } else { "\u{F0208}" },
                    t.gray,
                    t,
                    move |_, _, cx| {
                        let _ = p1.update(cx, |this, cx| {
                            if let Some(pw) = &mut this.password {
                                pw.reveal = !pw.reveal;
                            }
                            cx.notify();
                        });
                    },
                ))
                .child(round_button(
                    "pw-ok",
                    "\u{F012C}",
                    if can_submit { t.accent } else { t.gray },
                    t,
                    move |_, _, cx| {
                        let _ = p2.update(cx, |this, cx| this.submit_password(cx));
                    },
                )),
        )
}

/// Capa invisible con teclado exclusivo: pasa las teclas al panel.
struct PasswordInput {
    panel: WeakEntity<Panel>,
    focus: FocusHandle,
}

impl PasswordInput {
    fn new(panel: WeakEntity<Panel>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        PasswordInput { panel, focus }
    }
}

impl Render for PasswordInput {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let panel = self.panel.clone();
        div().size_full().track_focus(&self.focus).on_key_down(move |ev: &KeyDownEvent, _, cx| {
            let _ = panel.update(cx, |p, cx| p.on_key(ev, cx));
        })
    }
}
