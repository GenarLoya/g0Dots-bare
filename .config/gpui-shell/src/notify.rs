//! Notificaciones: servidor `org.freedesktop.Notifications` (sustituye a mako) y su
//! "isla" líquida bajo el reloj, en el centro de la barra.
//!
//! Servidor: D-Bus en el bus de sesión (zbus). Notify / CloseNotification /
//! GetCapabilities / GetServerInformation, con `replaces_id`, urgencia, tiempo de
//! expiración y acciones; emite NotificationClosed y ActionInvoked.
//!
//! Isla: popup de la barra pegado a su borde inferior, con esquinas cóncavas a los dos
//! lados. Nace estrecha, se estira hacia los lados y hacia abajo con un rebote, y cada
//! notificación nueva empuja la altura con un muelle; vacía, se recoge en la barra.
//! Clic: acción por defecto (o descartar). Con el ratón encima no caduca.
//!
//! No molestar: estado propio (guardado en $XDG_STATE_HOME/gpui-shell/dnd); con él
//! activo solo se muestran las críticas.

use crate::theme::Theme;
use gpui::{
    AnyWindowHandle, App, AppContext, Bounds, Context, Entity, FontWeight, Global, Hsla,
    IntoElement, MouseButton, PathBuilder, Render, SharedString, Window,
    WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, canvas, div, img,
    point, popup::*, prelude::*, px, size,
};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        OnceLock,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};
use zbus::zvariant::{OwnedValue, Value};

const PATH: &str = "/org/freedesktop/Notifications";
const IFACE: &str = "org.freedesktop.Notifications";

/// Ancho del cuerpo de la isla.
const W: f32 = 360.;
/// Esquinas cóncavas de unión con la barra y radio de las de abajo.
const FILLET: f32 = 14.;
const RADIUS: f32 = 16.;
/// Ancho con el que nace (más o menos el del reloj).
const START_W: f32 = 80.;
const OPEN_MS: f32 = 480.;
const CLOSE_MS: f32 = 260.;
const CARD_IN_MS: f32 = 260.;
const CARD_OUT_MS: f32 = 180.;
const PAD: f32 = 8.;
const MAX_VISIBLE: usize = 4;
const DEFAULT_TIMEOUT: u64 = 5000;
const SPRING_K: f32 = 300.;
const SPRING_DAMP: f32 = 0.72;

// ---------------------------------------------------------------- Modelo

#[derive(Clone, Copy, PartialEq, Debug)]
enum Urgency {
    Low,
    Normal,
    Critical,
}

/// Motivo de cierre (especificación de notificaciones).
#[derive(Clone, Copy)]
enum Reason {
    Expired = 1,
    Dismissed = 2,
    Closed = 3,
}

#[derive(Clone)]
struct Note {
    id: u32,
    app: SharedString,
    summary: SharedString,
    body: SharedString,
    icon: Option<PathBuf>,
    urgency: Urgency,
    /// (clave, etiqueta); "default" = clic en la tarjeta.
    actions: Vec<(String, SharedString)>,
    timeout: Option<Duration>,
}

/// Lo que llega del hilo de D-Bus.
enum Event {
    Notify(Note),
    Close(u32),
}

struct Card {
    note: Note,
    born: Instant,
    /// Caduca a esta hora (se aplaza mientras el ratón está encima).
    expires: Option<Instant>,
    dying: Option<Instant>,
    hovered: bool,
}

pub struct Notifications {
    cards: Vec<Card>,
    window: Option<AnyWindowHandle>,
    opening: bool,
    dnd: bool,
}

#[derive(Clone)]
pub struct NotifyEntity(pub Entity<Notifications>);
impl Global for NotifyEntity {}

fn dnd_file() -> PathBuf {
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/state"));
    base.join("gpui-shell/dnd")
}

pub fn dnd(cx: &App) -> bool {
    cx.global::<NotifyEntity>().0.read(cx).dnd
}

pub fn toggle_dnd(cx: &mut App) {
    let e = cx.global::<NotifyEntity>().0.clone();
    e.update(cx, |n, cx| {
        n.dnd = !n.dnd;
        let f = dnd_file();
        if n.dnd {
            let _ = f.parent().map(std::fs::create_dir_all);
            let _ = std::fs::write(&f, "1\n");
            // Las que estaban a la vista (no críticas) se van.
            for c in &mut n.cards {
                if c.note.urgency != Urgency::Critical && c.dying.is_none() {
                    c.dying = Some(Instant::now());
                }
            }
        } else {
            let _ = std::fs::remove_file(&f);
        }
        cx.notify();
    });
    cx.refresh_windows();
}

// ---------------------------------------------------------------- D-Bus

fn bus() -> Option<&'static zbus::blocking::Connection> {
    BUS.get()
}

static BUS: OnceLock<zbus::blocking::Connection> = OnceLock::new();

struct Server {
    tx: futures::channel::mpsc::UnboundedSender<Event>,
    next: AtomicU32,
}

/// Quita el marcado sencillo (<b>, <i>, <a href>...) y las entidades más comunes.
fn strip_markup(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for ch in s.chars() {
        match ch {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'")
}

/// Icono: ruta directa, file:// o nombre buscado en hicolor/pixmaps (solo PNG).
fn resolve_icon(name: &str) -> Option<PathBuf> {
    let name = name.strip_prefix("file://").unwrap_or(name);
    if name.is_empty() {
        return None;
    }
    let p = PathBuf::from(name);
    if p.is_absolute() {
        return p.is_file().then_some(p);
    }
    let dirs = [
        "/usr/share/icons/hicolor/48x48/apps",
        "/usr/share/icons/hicolor/64x64/apps",
        "/usr/share/icons/hicolor/128x128/apps",
        "/usr/share/icons/hicolor/256x256/apps",
        "/usr/share/pixmaps",
    ];
    dirs.iter().map(|d| PathBuf::from(d).join(format!("{name}.png"))).find(|p| p.is_file())
}

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Server {
    fn get_capabilities(&self) -> Vec<&str> {
        vec!["body", "actions", "persistence"]
    }

    #[allow(clippy::too_many_arguments)]
    fn notify(
        &self,
        app_name: String,
        replaces_id: u32,
        app_icon: String,
        summary: String,
        body: String,
        actions: Vec<String>,
        hints: HashMap<String, OwnedValue>,
        expire_timeout: i32,
    ) -> u32 {
        let id = if replaces_id != 0 { replaces_id } else { self.next.fetch_add(1, Ordering::Relaxed) };
        let urgency = match hints.get("urgency").map(|v| &**v) {
            Some(Value::U8(0)) => Urgency::Low,
            Some(Value::U8(2)) => Urgency::Critical,
            _ => Urgency::Normal,
        };
        let image = match hints.get("image-path").or_else(|| hints.get("image_path")).map(|v| &**v) {
            Some(Value::Str(s)) => resolve_icon(s),
            _ => None,
        };
        let timeout = match expire_timeout {
            0 => None,
            t if t > 0 => Some(Duration::from_millis(t as u64)),
            // -1: por defecto; las críticas no caducan.
            _ if urgency == Urgency::Critical => None,
            _ => Some(Duration::from_millis(DEFAULT_TIMEOUT)),
        };
        let actions = actions
            .chunks(2)
            .filter(|c| c.len() == 2)
            .map(|c| (c[0].clone(), SharedString::from(c[1].clone())))
            .collect();
        let note = Note {
            id,
            app: app_name.into(),
            summary: strip_markup(&summary).into(),
            body: strip_markup(&body).trim().to_string().into(),
            icon: image.or_else(|| resolve_icon(&app_icon)),
            urgency,
            actions,
            timeout,
        };
        let _ = self.tx.unbounded_send(Event::Notify(note));
        id
    }

    fn close_notification(&self, id: u32) {
        let _ = self.tx.unbounded_send(Event::Close(id));
    }

    fn get_server_information(&self) -> (String, String, String, String) {
        ("gpui-shell".into(), "g0".into(), env!("CARGO_PKG_VERSION").into(), "1.2".into())
    }
}

fn emit_closed(id: u32, reason: Reason) {
    if let Some(conn) = bus() {
        let _ = conn.emit_signal(None::<&str>, PATH, IFACE, "NotificationClosed", &(id, reason as u32));
    }
}

fn emit_action(id: u32, key: &str) {
    if let Some(conn) = bus() {
        let _ = conn.emit_signal(None::<&str>, PATH, IFACE, "ActionInvoked", &(id, key));
    }
}

/// Arranca el servidor y registra la entidad global.
pub fn init(cx: &mut App) {
    let entity = cx.new(|_| Notifications { cards: Vec::new(), window: None, opening: false, dnd: dnd_file().exists() });
    cx.set_global(NotifyEntity(entity.clone()));

    let (tx, mut rx) = futures::channel::mpsc::unbounded::<Event>();
    let server = Server { tx, next: AtomicU32::new(1) };
    match zbus::blocking::connection::Builder::session()
        .and_then(|b| b.name(IFACE))
        .and_then(|b| b.serve_at(PATH, server))
        .and_then(|b| b.build())
    {
        Ok(conn) => {
            let _ = BUS.set(conn);
        }
        Err(e) => log::warn!("notificaciones: no se pudo tomar {IFACE} (¿mako en marcha?): {e}"),
    }

    cx.spawn(async move |cx| {
        use futures::StreamExt;
        while let Some(ev) = rx.next().await {
            entity.update(cx, |n, cx| {
                match ev {
                    Event::Notify(note) => n.push(note),
                    Event::Close(id) => n.dismiss(id, Reason::Closed),
                }
                cx.notify();
            });
            cx.update(|cx| ensure_window(&entity, cx));
        }
    })
    .detach();

    // Caducidad.
    let e = cx.global::<NotifyEntity>().0.clone();
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(Duration::from_millis(150)).await;
            e.update(cx, |n, cx| {
                let now = Instant::now();
                let mut changed = false;
                for c in &mut n.cards {
                    if c.hovered {
                        // Con el ratón encima no caduca: se aplaza.
                        if let Some(t) = &mut c.expires {
                            *t = (*t).max(now + Duration::from_millis(1500));
                        }
                    } else if c.dying.is_none() && c.expires.is_some_and(|t| now >= t) {
                        c.dying = Some(now);
                        emit_closed(c.note.id, Reason::Expired);
                        changed = true;
                    }
                }
                if changed {
                    cx.notify();
                }
            });
        }
    })
    .detach();
}

impl Notifications {
    fn push(&mut self, note: Note) {
        if self.dnd && note.urgency != Urgency::Critical {
            return;
        }
        let expires = note.timeout.map(|t| Instant::now() + t);
        // replaces_id: se actualiza en su sitio.
        if let Some(c) = self.cards.iter_mut().find(|c| c.note.id == note.id && c.dying.is_none()) {
            c.note = note;
            c.expires = expires;
            return;
        }
        self.cards.insert(0, Card { note, born: Instant::now(), expires, dying: None, hovered: false });
        // Las más antiguas, fuera de la vista.
        let alive: Vec<usize> = self.cards.iter().enumerate().filter(|(_, c)| c.dying.is_none()).map(|(i, _)| i).collect();
        for &i in alive.iter().skip(MAX_VISIBLE) {
            self.cards[i].dying = Some(Instant::now());
            emit_closed(self.cards[i].note.id, Reason::Expired);
        }
    }

    fn dismiss(&mut self, id: u32, reason: Reason) {
        if let Some(c) = self.cards.iter_mut().find(|c| c.note.id == id && c.dying.is_none()) {
            c.dying = Some(Instant::now());
            emit_closed(id, reason);
        }
    }

    fn invoke(&mut self, id: u32, key: &str) {
        emit_action(id, key);
        self.dismiss(id, Reason::Dismissed);
    }

    fn alive(&self) -> bool {
        self.cards.iter().any(|c| c.dying.is_none())
    }
}

// ---------------------------------------------------------------- Isla

fn ensure_window(entity: &Entity<Notifications>, cx: &mut App) {
    let n = entity.read(cx);
    if !n.alive() || n.window.is_some() || n.opening {
        return;
    }
    let Some(bar) = crate::popup::bar(cx) else { return };
    let Ok(bar_size) = bar.update(cx, |_, window, _| window.viewport_size()) else { return };
    entity.update(cx, |n, _| n.opening = true);
    let model = entity.clone();
    let task = cx.open_window(
        WindowOptions {
            titlebar: None,
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: point(px(0.), px(0.)),
                size: size(px(W + 2. * FILLET), px(140.)),
            })),
            focus: false,
            app_id: Some("gpui-shell".to_string()),
            window_background: WindowBackgroundAppearance::Transparent,
            kind: WindowKind::AnchoredPopup(PopupOptions {
                parent: bar,
                anchor_rect: Bounds { origin: point(px(0.), px(0.)), size: bar_size },
                anchor: PopupAnchor::Bottom,
                gravity: PopupGravity::Bottom,
                constraint_adjustment: PopupConstraintAdjustment::empty(),
                // 1px hacia arriba para tapar el borde de la barra.
                offset: point(px(0.), px(-1.)),
                grab: false,
            }),
            ..Default::default()
        },
        move |_, cx| cx.new(|cx| Island::new(model, cx)),
    );
    let entity = entity.clone();
    cx.spawn(async move |cx| {
        let handle: Option<AnyWindowHandle> = task.await.ok().map(Into::into);
        entity.update(cx, |n, _| {
            n.opening = false;
            n.window = handle;
        });
    })
    .detach();
}

fn ease_out_cubic(t: f32) -> f32 {
    1. - (1. - t).powi(3)
}

fn ease_out_back(t: f32) -> f32 {
    let (c1, c3) = (1.3, 2.3);
    1. + c3 * (t - 1.).powi(3) + c1 * (t - 1.).powi(2)
}

fn slow() -> f32 {
    std::env::var("GPUI_SHELL_ANIM_SLOW").ok().and_then(|v| v.parse().ok()).unwrap_or(1.)
}

struct Island {
    model: Entity<Notifications>,
    opened: Instant,
    closing: Option<Instant>,
    content_h: Option<f32>,
    shown_h: f32,
    velocity: f32,
    last_frame: Option<Instant>,
    /// Alto actual de la ventana (se agranda al momento y se encoge al terminar).
    win_h: f32,
    slow: f32,
}

impl Island {
    fn new(model: Entity<Notifications>, cx: &mut Context<Self>) -> Self {
        cx.observe(&model, |this: &mut Self, model, cx| {
            // Llega otra mientras se recogía: vuelve a abrirse desde donde estaba.
            if this.closing.is_some() && model.read(cx).alive() {
                this.closing = None;
            }
            cx.notify();
        })
        .detach();
        cx.observe_global::<Theme>(|_, cx| cx.notify()).detach();
        Island {
            model,
            opened: Instant::now(),
            closing: None,
            content_h: None,
            shown_h: 0.,
            velocity: 0.,
            last_frame: None,
            win_h: 140.,
            slow: slow(),
        }
    }

    /// (ancho 0..1, alto 0..~1.1, opacidad del contenido); None = terminó de cerrarse.
    fn progress(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<(f32, f32, f32)> {
        let now = Instant::now();
        let mut animating = false;

        // Tarjetas que terminaron de salir: fuera.
        let model = self.model.clone();
        let any_dying = model.update(cx, |n, _| {
            n.cards.retain(|c| c.dying.is_none_or(|d| d.elapsed().as_secs_f32() * 1000. < CARD_OUT_MS * slow()));
            n.cards.iter().any(|c| c.dying.is_some() || c.born.elapsed().as_secs_f32() * 1000. < CARD_IN_MS * slow())
        });
        animating |= any_dying;
        if !model.read(cx).alive() && self.closing.is_none() && !any_dying {
            self.closing = Some(now);
        }

        let t = (self.opened.elapsed().as_secs_f32() * 1000. / (OPEN_MS * self.slow)).min(1.);
        let (mut w, mut h, mut o) =
            (ease_out_cubic((t * 1.15).min(1.)), ease_out_back(t), ((t - 0.4) / 0.6).clamp(0., 1.));
        animating |= t < 1.;
        if let Some(c) = self.closing {
            let k = (c.elapsed().as_secs_f32() * 1000. / (CLOSE_MS * self.slow)).min(1.);
            if k >= 1. {
                return None;
            }
            let e = 1. - ease_out_cubic(k);
            w = w.min(e);
            h = h.min(e);
            o = o.min(((1. - k) * 2. - 1.).clamp(0., 1.));
            animating = true;
        }

        // Altura: muelle por tiempo hacia la del contenido.
        let dt = self.last_frame.map(|t| (now - t).as_secs_f32() / self.slow).unwrap_or(0.).min(1. / 30.);
        self.last_frame = Some(now);
        if let Some(target) = self.content_h {
            let damping = 2. * SPRING_K.sqrt() * SPRING_DAMP;
            let steps = (dt / 0.004).ceil().max(1.) as u32;
            let step = dt / steps as f32;
            for _ in 0..steps {
                let a = SPRING_K * (target - self.shown_h) - damping * self.velocity;
                self.velocity += a * step;
                self.shown_h += self.velocity * step;
            }
            if (self.shown_h - target).abs() < 0.3 && self.velocity.abs() < 4. {
                self.shown_h = target;
                self.velocity = 0.;
            } else {
                animating = true;
            }
            self.shown_h = self.shown_h.max(0.);

            // La ventana se agranda al momento y se encoge al asentarse: así la zona
            // transparente no tapa clics de lo que hay debajo.
            let want = (target.max(self.shown_h) * 1.12 + FILLET + 4.).ceil();
            if want > self.win_h || (!animating && want < self.win_h - 1.) {
                self.win_h = want;
                window.resize(size(px(W + 2. * FILLET), px(want)));
            }
        }
        if animating {
            window.request_animation_frame();
        }
        Some((w, h, o))
    }
}

fn glyph_for(app: &str, urgency: Urgency) -> &'static str {
    if urgency == Urgency::Critical {
        return "\u{F0026}";
    }
    match app.to_ascii_lowercase().as_str() {
        "wifi" => "\u{F05A9}",
        "bluetooth" => "\u{F00AF}",
        "ethernet" => "\u{F0200}",
        "theme" => "\u{F0E09}",
        a if a.contains("screenshot") || a.contains("grim") => "\u{F0104}",
        a if a.contains("volume") || a.contains("audio") => "\u{F057E}",
        _ => "\u{F009A}",
    }
}

impl Render for Island {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some((pw, ph, opacity)) = self.progress(window, cx) else {
            let model = self.model.clone();
            model.update(cx, |n, _| n.window = None);
            window.on_next_frame(|window, _| window.remove_window());
            // Si llegó otra justo ahora, se abre una isla nueva.
            cx.defer(move |cx| ensure_window(&model, cx));
            return div().into_any_element();
        };
        let t = cx.global::<Theme>().clone();
        let full_w = W + 2. * FILLET;
        let c = full_w / 2.;
        let body_w = START_W + (W - START_W) * pw;
        let (x0, x1) = (c - body_w / 2., c + body_w / 2.);
        let h = (self.shown_h * ph).max(0.);
        let fill = t.bar_bg();
        let me = cx.entity().downgrade();
        let slow = self.slow;

        let n = self.model.read(cx);
        let cards: Vec<_> = n
            .cards
            .iter()
            .map(|card| {
                let note = card.note.clone();
                let (k_in, k_out) = (
                    (card.born.elapsed().as_secs_f32() * 1000. / (CARD_IN_MS * slow)).min(1.),
                    card.dying.map(|d| (d.elapsed().as_secs_f32() * 1000. / (CARD_OUT_MS * slow)).min(1.)),
                );
                (note, ease_out_cubic(k_in), k_out.map(ease_out_cubic))
            })
            .collect();
        let model = self.model.clone();

        let list = div().flex().flex_col().gap(px(6.)).p(px(PAD)).children(cards.into_iter().map(|(note, e_in, e_out)| {
            let id = note.id;
            let alpha = e_in * (1. - e_out.unwrap_or(0.));
            // Entra cayendo desde la barra; sale encogiéndose.
            let dy = -10. * (1. - e_in);
            let (m1, m2, m3, m4) = (model.clone(), model.clone(), model.clone(), model.clone());
            let default = note.actions.iter().any(|(k, _)| k == "default");
            let accent = if note.urgency == Urgency::Critical { t.red } else { t.accent };
            let hover = Hsla { a: 0.11, ..t.fg };
            let surface = Hsla { a: 0.06, ..t.fg };
            let icon = match &note.icon {
                Some(p) => img(p.clone()).size(px(32.)).rounded(px(6.)).into_any_element(),
                None => div()
                    .size(px(32.))
                    .flex_none()
                    .rounded(px(8.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(Hsla { a: 0.18, ..accent })
                    .text_color(accent)
                    .text_size(px(16.))
                    .child(glyph_for(&note.app, note.urgency))
                    .into_any_element(),
            };
            let buttons: Vec<_> = note
                .actions
                .iter()
                .filter(|(k, _)| k != "default")
                .enumerate()
                .map(|(i, (key, label))| {
                    let (key, model) = (key.clone(), model.clone());
                    div()
                        .id(("act", (id as usize) << 8 | i))
                        .px(px(10.))
                        .py(px(4.))
                        .rounded(px(6.))
                        .bg(surface)
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(move |_, _, cx| {
                            model.update(cx, |n, cx| {
                                n.invoke(id, &key);
                                cx.notify();
                            })
                        })
                        .child(label.clone())
                })
                .collect();
            div()
                .id(("note", id as usize))
                .relative()
                .top(px(dy))
                .opacity(alpha)
                .flex()
                .gap(px(10.))
                .p(px(10.))
                .rounded(px(10.))
                .bg(surface)
                .when(note.urgency == Urgency::Critical, |d| d.border_1().border_color(Hsla { a: 0.6, ..t.red }))
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .on_hover(move |h, _, cx| {
                    let h = *h;
                    m1.update(cx, |n, _| {
                        if let Some(c) = n.cards.iter_mut().find(|c| c.note.id == id) {
                            c.hovered = h;
                        }
                    })
                })
                .on_click(move |_, _, cx| {
                    m2.update(cx, |n, cx| {
                        if default {
                            n.invoke(id, "default");
                        } else {
                            n.dismiss(id, Reason::Dismissed);
                        }
                        cx.notify();
                    })
                })
                .child(icon)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                // Sitio para el botón de cerrar.
                                .pr(px(16.))
                                .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().child(note.summary.clone()))
                                .child(div().text_size(px(10.)).text_color(t.gray).whitespace_nowrap().child(note.app.clone())),
                        )
                        .when(!note.body.is_empty(), |d| {
                            d.child(
                                div()
                                    .text_size(px(11.))
                                    .font_weight(FontWeight::NORMAL)
                                    .text_color(Hsla { a: 0.8, ..t.fg })
                                    .child(truncate(&note.body, 220)),
                            )
                        })
                        .when(!buttons.is_empty(), |d| d.child(div().flex().flex_wrap().gap(px(6.)).pt(px(4.)).children(buttons))),
                )
                // Cerrar.
                .child(
                    div()
                        .id(("close", id as usize))
                        .absolute()
                        .top(px(4.))
                        .right(px(4.))
                        .size(px(18.))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(11.))
                        .text_color(t.gray)
                        .hover(move |s| s.bg(hover))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(move |_, _, cx| {
                            m3.update(cx, |n, cx| {
                                n.dismiss(id, Reason::Dismissed);
                                cx.notify();
                            })
                        })
                        .child("\u{F0156}"),
                )
                .on_mouse_down(MouseButton::Middle, move |_, _, cx| {
                    m4.update(cx, |n, cx| {
                        n.dismiss(id, Reason::Dismissed);
                        cx.notify();
                    })
                })
        }));

        div()
            .size_full()
            .font_family(crate::bar::FONT)
            .text_size(px(12.))
            .font_weight(FontWeight::BOLD)
            .text_color(t.fg)
            // Forma: esquinas cóncavas con la barra a los dos lados y redondeadas abajo.
            .child(
                canvas(
                    |_, _, _| (),
                    move |b, _, window, _| {
                        if h < 0.5 {
                            return;
                        }
                        let o = b.origin;
                        let p = |x: f32, y: f32| point(o.x + px(x), o.y + px(y));
                        let f = FILLET.min(h);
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
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(px(FILLET))
                    .w(px(W))
                    .h(px(h))
                    .overflow_hidden()
                    .opacity(opacity)
                    .child(
                        div().relative().child(list).child(
                            canvas(
                                move |b, _, cx| {
                                    let ch = f32::from(b.size.height);
                                    let _ = me.update(cx, |this, cx| {
                                        if this.content_h.is_none_or(|h| (h - ch).abs() > 0.5) {
                                            if this.content_h.is_none() {
                                                this.shown_h = ch;
                                            }
                                            this.content_h = Some(ch);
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

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        s.chars().take(max).collect::<String>() + "…"
    }
}
