//! Popup "líquido": una gota pegada al borde inferior de la barra, bajo un módulo, con
//! esquinas cóncavas a los dos lados. Nace estrecha, se estira hacia los lados y hacia
//! abajo con un rebote; la altura sigue al contenido con un muelle y al cerrarse se
//! recoge en la barra. La usa el calendario del reloj (hover y clic).
//!
//! Con grab (menú de clic), el compositor cierra el popup al hacer clic fuera y gpui lo
//! destruye al instante; entonces se abre una copia sin grab que solo hace la
//! animación de cierre (como el panel de control).

use crate::{popup::Content, theme::Theme};
use gpui::{
    AnyView, AnyWindowHandle, App, Bounds, Context, FontWeight, IntoElement, PathBuilder, Pixels,
    Render, Size, Window, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions,
    canvas, div, point, popup::*, prelude::*, px, size,
};
use std::time::{Duration, Instant};

const FILLET: f32 = 12.;
const RADIUS: f32 = 14.;
const OPEN_MS: f32 = 440.;
const CLOSE_MS: f32 = 230.;
const SPRING_K: f32 = 300.;
const SPRING_DAMP: f32 = 0.72;
/// Margen bajo la gota (para el rebote) en el tamaño de la ventana.
const SLACK: f32 = 1.12;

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

#[derive(Clone)]
struct Place {
    parent: AnyWindowHandle,
    /// Columna del módulo, de arriba abajo de la barra.
    anchor: Bounds<Pixels>,
    grab: bool,
}

/// Estado para la copia fantasma.
#[derive(Clone, Copy)]
struct Snapshot {
    content: Size<Pixels>,
    shown_h: f32,
}

pub struct Liquid {
    view: AnyView,
    make: Content,
    place: Place,
    opened: Instant,
    closing: Option<Instant>,
    /// Tamaño natural del contenido (tras el layout).
    content: Option<Size<Pixels>>,
    shown_h: f32,
    velocity: f32,
    last_frame: Option<Instant>,
    win: Size<Pixels>,
    slow: f32,
}

impl Liquid {
    fn new(place: Place, make: Content, snap: Option<Snapshot>, win: Size<Pixels>, cx: &mut Context<Self>) -> Self {
        let view = (make.make)(cx);
        let now = Instant::now();
        let mut l = Liquid {
            view,
            make,
            place,
            opened: now,
            closing: None,
            content: None,
            shown_h: 0.,
            velocity: 0.,
            last_frame: None,
            win,
            slow: slow(),
        };
        if let Some(s) = snap {
            l.content = Some(s.content);
            l.shown_h = s.shown_h;
            l.opened = now.checked_sub(Duration::from_secs(10)).unwrap_or(now);
            l.closing = Some(now);
            return l;
        }
        if l.place.grab {
            cx.on_release(|this: &mut Self, cx| {
                // El compositor lo cerró (clic fuera): la animación la hace una copia.
                if this.closing.is_none() {
                    if let Some(content) = this.content {
                        let snap = Snapshot { content, shown_h: this.shown_h };
                        let (place, make, win) = (this.place.clone(), this.make.clone(), this.win);
                        cx.defer(move |cx| {
                            open_at(Place { grab: false, ..place }, make, Some(snap), win, cx).detach()
                        });
                    }
                }
            })
            .detach();
        }
        cx.observe_global::<Theme>(|_, cx| cx.notify()).detach();
        l
    }

    /// Empieza la animación de cierre; la ventana se elimina al terminar.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        if self.closing.is_none() {
            self.closing = Some(Instant::now());
            cx.notify();
        }
    }

    fn progress(&mut self, window: &mut Window) -> Option<(f32, f32, f32)> {
        let now = Instant::now();
        let t = (self.opened.elapsed().as_secs_f32() * 1000. / (OPEN_MS * self.slow)).min(1.);
        let (mut w, mut h, mut o) =
            (ease_out_cubic((t * 1.15).min(1.)), ease_out_back(t), ((t - 0.4) / 0.6).clamp(0., 1.));
        let mut animating = t < 1.;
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
        let dt = self.last_frame.map(|t| (now - t).as_secs_f32() / self.slow).unwrap_or(0.).min(1. / 30.);
        self.last_frame = Some(now);
        if let Some(c) = self.content {
            let target = f32::from(c.height);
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
            // La ventana se agranda al momento y se encoge al asentarse.
            let want_w = (f32::from(c.width) + 2. * FILLET).ceil();
            let want_h = (target.max(self.shown_h) * SLACK + FILLET + 4.).ceil();
            let (have_w, have_h) = (f32::from(self.win.width), f32::from(self.win.height));
            if (want_w - have_w).abs() > 0.5 || want_h > have_h || (!animating && want_h < have_h - 1.) {
                self.win = size(px(want_w), px(want_h));
                window.resize(self.win);
            }
        }
        if animating {
            window.request_animation_frame();
        }
        Some((w, h, o))
    }
}

impl Render for Liquid {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some((pw, ph, opacity)) = self.progress(window) else {
            window.on_next_frame(|window, _| window.remove_window());
            return div().into_any_element();
        };
        let t = cx.global::<Theme>().clone();
        let win_w = f32::from(self.win.width);
        let cw = self.content.map(|c| f32::from(c.width)).unwrap_or(win_w - 2. * FILLET);
        let c = win_w / 2.;
        let body_w = cw * (0.35 + 0.65 * pw);
        let (x0, x1) = (c - body_w / 2., c + body_w / 2.);
        let h = (self.shown_h * ph).max(0.);
        let fill = t.bar_bg();
        let me = cx.entity().downgrade();

        div()
            .size_full()
            .font_family(crate::bar::FONT)
            .text_size(px(12.))
            .font_weight(FontWeight::BOLD)
            .text_color(t.fg)
            .whitespace_nowrap()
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
            // Contenido centrado, recortado a la gota mientras crece.
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w(px(win_w))
                    .h(px(h))
                    .overflow_hidden()
                    .opacity(opacity)
                    .flex()
                    .justify_center()
                    // Sin estirar al hijo: su altura natural es la que se mide.
                    .items_start()
                    .child(
                        div().flex_none().relative().p(px(10.)).child(self.view.clone()).child(
                            canvas(
                                move |b, _, cx| {
                                    let s = size(b.size.width.ceil(), b.size.height.ceil());
                                    let _ = me.update(cx, |this, cx| {
                                        let changed = this.content.is_none_or(|c| {
                                            (c.width - s.width).abs() > px(0.5) || (c.height - s.height).abs() > px(0.5)
                                        });
                                        if changed {
                                            if this.content.is_none() {
                                                this.shown_h = f32::from(s.height);
                                            }
                                            this.content = Some(s);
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

/// Abre una gota bajo `anchor` (rectángulo del módulo en la barra `parent`, de alto
/// `bar_h`). `guess`: tamaño aproximado del contenido.
pub fn open(
    parent: AnyWindowHandle,
    anchor: Bounds<Pixels>,
    bar_h: Pixels,
    guess: Size<Pixels>,
    grab: bool,
    make: Content,
    cx: &mut App,
) -> gpui::Task<anyhow::Result<AnyWindowHandle>> {
    // La columna del módulo de arriba abajo de la barra: la gota sale de su borde.
    let anchor = Bounds { origin: point(anchor.origin.x, px(0.)), size: size(anchor.size.width, bar_h) };
    let win = size(guess.width + px(2. * FILLET), guess.height * SLACK + px(FILLET + 4.));
    open_at(Place { parent, anchor, grab }, make, None, win, cx)
}

fn open_at(
    place: Place,
    make: Content,
    snap: Option<Snapshot>,
    win: Size<Pixels>,
    cx: &mut App,
) -> gpui::Task<anyhow::Result<AnyWindowHandle>> {
    let p = place.clone();
    let task = cx.open_window(
        WindowOptions {
            titlebar: None,
            window_bounds: Some(WindowBounds::Windowed(Bounds { origin: point(px(0.), px(0.)), size: win })),
            focus: p.grab,
            app_id: Some("gpui-shell".to_string()),
            window_background: WindowBackgroundAppearance::Transparent,
            kind: WindowKind::AnchoredPopup(PopupOptions {
                parent: p.parent,
                anchor_rect: p.anchor,
                anchor: PopupAnchor::Bottom,
                gravity: PopupGravity::Bottom,
                constraint_adjustment: PopupConstraintAdjustment::SLIDE_X,
                // 1px hacia arriba para tapar el borde de la barra.
                offset: point(px(0.), px(-1.)),
                grab: p.grab,
            }),
            ..Default::default()
        },
        move |_, cx| cx.new(|cx| Liquid::new(place, make, snap, win, cx)),
    );
    cx.spawn(async move |_| Ok(task.await?.into()))
}
