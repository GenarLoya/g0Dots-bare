//! Panel de control "líquido" (prueba de concepto): Wi-Fi y Bluetooth.
//!
//! Es un xdg_popup pegado al borde inferior de la barra, del mismo color, cuya forma
//! se dibuja a mano: esquinas cóncavas donde se une a la barra y redondeadas abajo.
//! Al abrirse, la forma nace con el ancho del módulo pulsado y se estira hacia abajo y
//! a los lados con un rebote elástico, como una gota; al cerrarse se recoge.
//!
//! Datos y acciones: ~/.config/scripts/wifi.py y bt.py (los mismos que usan los menús
//! de Walker), con MENU_NO_REOPEN=1 para que no reabran Walker.

use crate::{source::poll, theme::Theme};
use gpui::{
    AnyWindowHandle, App, Bounds, Context, FocusHandle, FontWeight, Hsla, IntoElement,
    MouseButton, PathBuilder, Pixels, Render, SharedString, Window, WindowBackgroundAppearance,
    WindowBounds, WindowKind, WindowOptions, canvas, div, point, popup::*, prelude::*, px, size,
};
use std::{
    path::PathBuf,
    process::Command,
    time::{Duration, Instant},
};

/// Ancho del cuerpo del panel.
const W: f32 = 360.;
/// Altura máxima del popup (el cuerpo mide lo que su contenido, hasta esto).
const MAX_H: f32 = 520.;
/// Radio de las esquinas cóncavas de unión con la barra.
const FILLET: f32 = 14.;
/// Radio de las esquinas inferiores.
const RADIUS: f32 = 16.;
const OPEN_MS: f32 = 420.;
const CLOSE_MS: f32 = 220.;

// ---------------------------------------------------------------- Datos

fn script(name: &str) -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
        .join(".config/scripts")
        .join(name)
}

fn run_script(name: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(script(name))
        .args(args)
        .env("MENU_NO_REOPEN", "1")
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Lanza una acción sin bloquear la interfaz; el sondeo recoge el resultado.
fn action(name: &'static str, args: Vec<String>) {
    std::thread::spawn(move || {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        run_script(name, &args)
    });
}

#[derive(Clone, PartialEq, Default)]
struct WifiNet {
    path: String,
    name: SharedString,
    secure: bool,
    signal: u32,
    connected: bool,
}

#[derive(Clone, PartialEq, Default)]
struct BtDev {
    mac: String,
    name: SharedString,
    paired: bool,
    connected: bool,
}

#[derive(Clone, PartialEq, Default)]
struct Data {
    loaded: bool,
    wifi_on: bool,
    wifi_state: SharedString,
    nets: Vec<WifiNet>,
    bt_on: bool,
    devs: Vec<BtDev>,
}

fn read_data() -> Data {
    let tsv = |s: Option<String>| -> Vec<Vec<String>> {
        s.unwrap_or_default()
            .lines()
            .filter(|l| !l.is_empty())
            .map(|l| l.split('\t').map(String::from).collect())
            .collect()
    };
    let wifi_status = tsv(run_script("wifi.py", &["status"]));
    let ws = wifi_status.first();
    let nets = tsv(run_script("wifi.py", &["list"]))
        .into_iter()
        .filter(|f| f.len() >= 6)
        .take(6)
        .map(|f| WifiNet {
            path: f[0].clone(),
            name: f[1].clone().into(),
            secure: f[2] != "open",
            signal: f[3].parse().unwrap_or(0),
            connected: f[4] == "1",
        })
        .collect();
    let bt_status = tsv(run_script("bt.py", &["status"]));
    let devs = tsv(run_script("bt.py", &["list"]))
        .into_iter()
        .filter(|f| f.len() >= 5)
        .take(6)
        .map(|f| BtDev {
            mac: f[0].clone(),
            name: f[1].clone().into(),
            paired: f[3] == "1",
            connected: f[4] == "1",
        })
        .collect();
    Data {
        loaded: true,
        wifi_on: ws.and_then(|f| f.get(1)).is_some_and(|v| v == "1"),
        wifi_state: ws
            .map(|f| match (f.get(2).map(String::as_str), f.get(3)) {
                (Some("connected"), Some(n)) if !n.is_empty() => n.clone(),
                (Some(s), _) => s.to_string(),
                _ => String::new(),
            })
            .unwrap_or_else(|| "unavailable".into())
            .into(),
        nets,
        bt_on: bt_status.first().and_then(|f| f.get(1)).is_some_and(|v| v == "1"),
        devs,
    }
}

// ---------------------------------------------------------------- Animación

fn ease_out_cubic(t: f32) -> f32 {
    1. - (1. - t).powi(3)
}

/// Rebote elástico suave: pasa de 1 y vuelve (efecto "gota").
fn ease_out_back(t: f32) -> f32 {
    let (c1, c3) = (1.4, 2.4);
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
    /// Bordes del módulo pulsado, en coordenadas del popup (de ahí nace la gota).
    neck: (f32, f32),
    bar: gpui::Size<Pixels>,
}

/// Contenido y altura con los que arranca una copia fantasma (ver `Panel::new`).
type Ghost = (Data, f32);

pub struct Panel {
    place: Placement,
    data: Data,
    opened: Instant,
    closing: Option<Instant>,
    /// Altura natural del contenido (medida tras el layout).
    content_h: f32,
    focus: FocusHandle,
}

impl Panel {
    /// `ghost`: en vez de un panel normal, una copia sin grab que solo hace la
    /// animación de cierre con ese contenido.
    ///
    /// Hace falta porque con grab el compositor cierra el popup él mismo al hacer clic
    /// fuera (popup_done) y gpui lo destruye al instante, sin dar tiempo a animar: si el
    /// panel desaparece sin haberlo cerrado nosotros, se abre al momento una copia
    /// fantasma en el mismo sitio que se recoge.
    fn new(place: Placement, ghost: Option<Ghost>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        if let Some((data, content_h)) = ghost {
            let now = Instant::now();
            return Panel {
                place,
                data,
                opened: now.checked_sub(Duration::from_secs(10)).unwrap_or(now),
                closing: Some(now),
                content_h,
                focus,
            };
        }
        poll(cx, "panel", Duration::from_secs(3), read_data, |this: &mut Self, d, cx| {
            this.data = d;
            cx.notify();
        });
        cx.on_release(|this: &mut Self, cx| {
            if this.closing.is_none() {
                let (place, ghost) = (this.place.clone(), (this.data.clone(), this.content_h));
                cx.defer(move |cx| open_at(place, Some(ghost), cx).detach());
            }
        })
        .detach();
        window.focus(&focus, cx);
        Panel {
            place,
            data: Data::default(),
            opened: Instant::now(),
            closing: None,
            content_h: 120.,
            focus,
        }
    }

    /// Empieza la animación de cierre; la ventana se elimina al terminar.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        if self.closing.is_none() {
            self.closing = Some(Instant::now());
            cx.notify();
        }
    }

    /// Progreso de la forma: (ancho 0..1, alto 0..~1.1, opacidad del contenido).
    fn progress(&self, window: &mut Window) -> Option<(f32, f32, f32)> {
        let t = (self.opened.elapsed().as_secs_f32() * 1000. / (OPEN_MS * slow())).min(1.);
        let (mut w, mut h, mut o) = (
            ease_out_cubic((t * 1.15).min(1.)),
            ease_out_back(t),
            ((t - 0.55) / 0.45).clamp(0., 1.),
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
        if animating {
            window.request_animation_frame();
        }
        Some((w, h, o))
    }
}

impl Render for Panel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some((pw, ph, opacity)) = self.progress(window) else {
            window.on_next_frame(|window, _| window.remove_window());
            return div().into_any_element();
        };
        let t = cx.global::<Theme>().clone();
        let body_h = self.content_h.min(MAX_H);
        let (n0, n1) = self.place.neck;
        // Cuerpo final: x de FILLET a FILLET + W. Interpolación desde el módulo.
        let x0 = lerp(n0, FILLET, pw);
        let x1 = lerp(n1, FILLET + W, pw);
        let h = (body_h * ph).max(0.);
        let fill = t.bar_bg();
        let entity = cx.entity().downgrade();

        div()
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, _, cx| {
                if ev.keystroke.key == "escape" {
                    this.close(cx);
                }
            }))
            // Clic en la zona transparente del popup = clic fuera.
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| this.close(cx)))
            .font_family(crate::bar::FONT)
            .text_size(px(12.))
            .font_weight(FontWeight::BOLD)
            .text_color(t.fg)
            .whitespace_nowrap()
            // Forma líquida.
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
                        path.line_to(p(x1 - r, h));
                        path.curve_to(p(x1, h - r), p(x1, h));
                        path.line_to(p(x1, f));
                        path.curve_to(p(x1 + f, 0.), p(x1, 0.));
                        path.close();
                        if let Ok(path) = path.build() {
                            window.paint_path(path, fill);
                        }
                    },
                )
                .absolute()
                .size_full(),
            )
            // Contenido, en la posición final del cuerpo; aparece al final de la animación.
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(px(FILLET))
                    .w(px(W))
                    .opacity(opacity)
                    // Los clics dentro del cuerpo no cierran el panel.
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(self.content(&t, cx))
                    .child(
                        canvas(
                            move |b, _, cx| {
                                let ch = f32::from(b.size.height);
                                let _ = entity.update(cx, |this, cx| {
                                    if (this.content_h - ch).abs() > 0.5 {
                                        this.content_h = ch;
                                        cx.notify();
                                    }
                                });
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .size_full(),
                    ),
            )
            .into_any_element()
    }
}

// ---------------------------------------------------------------- Contenido

fn toggle(on: bool, t: &Theme) -> impl IntoElement {
    div()
        .w(px(30.))
        .h(px(16.))
        .rounded_full()
        .p(px(2.))
        .flex()
        .when(on, |d| d.justify_end())
        .bg(if on { t.accent } else { Hsla { a: 0.35, ..t.gray } })
        .child(div().size(px(12.)).rounded_full().bg(if on { t.bg } else { t.fg }))
}

fn section_header(
    id: &'static str,
    icon: &'static str,
    title: &'static str,
    subtitle: SharedString,
    on: bool,
    t: &Theme,
    on_toggle: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(px(10.))
        .child(
            div()
                .size(px(30.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(15.))
                .bg(if on { t.accent } else { Hsla { a: 0.25, ..t.gray } })
                .text_color(if on { t.bg } else { t.fg })
                .child(icon),
        )
        .child(
            div()
                .flex_1()
                .flex()
                .flex_col()
                .child(title)
                .child(div().text_size(px(11.)).text_color(t.gray).child(subtitle)),
        )
        .child(
            div()
                .id(id)
                .cursor_pointer()
                .on_click(move |_, _, cx| on_toggle(cx))
                .child(toggle(on, t)),
        )
}

fn row(
    id: (&'static str, usize),
    icon: &'static str,
    name: SharedString,
    detail: SharedString,
    active: bool,
    t: &Theme,
    on_click: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    let hover = Hsla { a: 0.08, ..t.fg };
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(8.))
        .py(px(5.))
        .rounded(px(8.))
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .when(active, |d| d.text_color(t.accent))
        .on_click(move |_, _, cx| on_click(cx))
        .child(div().w(px(16.)).child(icon))
        .child(div().flex_1().overflow_hidden().child(name))
        .child(div().text_size(px(11.)).text_color(t.gray).child(detail))
}

fn wifi_icon(signal: u32) -> &'static str {
    ["\u{F092F}", "\u{F091F}", "\u{F0922}", "\u{F0925}", "\u{F0928}"][crate::source::level(signal, 5)]
}

impl Panel {
    fn content(&self, t: &Theme, _cx: &mut Context<Self>) -> impl IntoElement {
        let d = &self.data;
        let muted = |s: &'static str| div().px(px(8.)).py(px(4.)).text_color(t.gray).child(s);

        let wifi_rows: Vec<_> = d
            .nets
            .iter()
            .enumerate()
            .map(|(i, n)| {
                let path = n.path.clone();
                let detail: SharedString = if n.connected {
                    "Connected".into()
                } else if n.secure {
                    format!("\u{F033E} {}%", n.signal).into()
                } else {
                    format!("{}%", n.signal).into()
                };
                row(("net", i), wifi_icon(n.signal), n.name.clone(), detail, n.connected, t, move |_| {
                    action("wifi.py", vec!["connect".into(), path.clone()])
                })
                .into_any_element()
            })
            .collect();

        let bt_rows: Vec<_> = d
            .devs
            .iter()
            .enumerate()
            .map(|(i, dev)| {
                let (mac, connected) = (dev.mac.clone(), dev.connected);
                let detail: SharedString = match (dev.connected, dev.paired) {
                    (true, _) => "Connected".into(),
                    (false, true) => "Paired".into(),
                    _ => "New".into(),
                };
                row(("bt", i), "\u{F00AF}", dev.name.clone(), detail, dev.connected, t, move |_| {
                    let verb = if connected { "disconnect" } else { "connect" };
                    action("bt.py", vec![verb.into(), mac.clone()])
                })
                .into_any_element()
            })
            .collect();

        let separator = div().h(px(1.)).my(px(10.)).bg(t.border());

        div()
            .flex()
            .flex_col()
            .px(px(14.))
            .pt(px(12.))
            .pb(px(14.))
            .child(section_header(
                "wifi-toggle",
                "\u{F05A9}",
                "Wi-Fi",
                if d.loaded { d.wifi_state.clone() } else { "…".into() },
                d.wifi_on,
                t,
                |_| action("wifi.py", vec!["toggle".into()]),
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .mt(px(6.))
                    .when(d.loaded && d.wifi_on && wifi_rows.is_empty(), |c| {
                        c.child(muted("No networks"))
                    })
                    .children(wifi_rows),
            )
            .child(separator)
            .child(section_header(
                "bt-toggle",
                "\u{F00AF}",
                "Bluetooth",
                match (d.loaded, d.bt_on) {
                    (false, _) => "…".into(),
                    (true, false) => "Off".into(),
                    (true, true) => {
                        let n = d.devs.iter().filter(|x| x.connected).count();
                        if n > 0 { format!("{n} connected").into() } else { "On".into() }
                    }
                },
                d.bt_on,
                t,
                |_| action("bt.py", vec!["toggle".into()]),
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .mt(px(6.))
                    .when(d.loaded && d.bt_on && bt_rows.is_empty(), |c| {
                        c.child(muted("No devices"))
                    })
                    .children(bt_rows)
                    .when(d.bt_on, |c| {
                        c.child(row(("bt-scan", 0), "\u{F0450}", "Scan for devices".into(), "".into(), false, t, |_| {
                            action("bt.py", vec!["scan".into()])
                        }))
                    }),
            )
    }
}

// ---------------------------------------------------------------- Apertura

/// Abre el panel bajo el módulo `module` (rectángulo en la ventana de la barra).
pub fn open(
    parent: AnyWindowHandle,
    module: Bounds<Pixels>,
    bar: gpui::Size<Pixels>,
    cx: &mut App,
) -> gpui::Task<anyhow::Result<AnyWindowHandle>> {
    let popup_w = W + 2. * FILLET;
    let bar_w = f32::from(bar.width);
    let (m0, m1) = (f32::from(module.left()), f32::from(module.right()));
    // Centrado bajo el módulo, sin salirse de la pantalla (las esquinas cóncavas sí
    // pueden quedar fuera).
    let x = ((m0 + m1) / 2. - popup_w / 2.).clamp(-FILLET, bar_w - popup_w + FILLET);
    open_at(Placement { parent, x, neck: (m0 - x, m1 - x), bar }, None, cx)
}

fn open_at(
    place: Placement,
    ghost: Option<Ghost>,
    cx: &mut App,
) -> gpui::Task<anyhow::Result<AnyWindowHandle>> {
    let popup_w = W + 2. * FILLET;
    let (bar_w, bar_h) = (f32::from(place.bar.width), f32::from(place.bar.height));
    let grab = ghost.is_none();
    let task = cx.open_window(
        WindowOptions {
            titlebar: None,
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: point(px(0.), px(0.)),
                size: size(px(popup_w), px(MAX_H)),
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
        move |window, cx| cx.new(|cx| Panel::new(place, ghost, window, cx)),
    );
    cx.spawn(async move |_| Ok(task.await?.into()))
}
