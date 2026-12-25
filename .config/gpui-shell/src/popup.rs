//! Popups nativos (xdg_popup sobre la superficie layer-shell de la barra).
//!
//! - Tooltips: se abren al pasar el ratón (tras un retardo) y se cierran al salir.
//! - Menús: se abren con clic (con "grab": el compositor los cierra al hacer clic fuera
//!   de la barra) y se cierran con otro clic en el mismo módulo o en otro de la barra.
//!
//! Cada popup se abre con un tamaño aproximado y, tras el primer layout, se ajusta al
//! tamaño natural de su contenido (Window::resize -> xdg_popup.reposition).

use crate::{
    panel::{Panel, View},
    theme::Theme,
};
use gpui::{
    AnyView, AnyWindowHandle, App, Bounds, Context, FontWeight, Global, IntoElement, Pixels,
    Render, SharedString, Size, Window, WindowBackgroundAppearance, WindowBounds, WindowKind,
    WindowOptions, canvas, div, point, popup::*, prelude::*, px, size,
};
use std::{cell::Cell, rc::Rc, time::Duration};

/// Rectángulo (coordenadas de la ventana de la barra) de un módulo, medido en cada frame.
pub type Rect = Rc<Cell<Bounds<Pixels>>>;

pub fn rect() -> Rect {
    Rc::new(Cell::new(Bounds::default()))
}

/// Envuelve `el` para ir guardando su rectángulo en `rect`.
pub fn tracked(el: impl IntoElement, rect: Rect) -> gpui::Div {
    div().relative().child(el).child(
        canvas(move |b, _, _| rect.set(b), |_, _, _, _| {})
            .absolute()
            .size_full(),
    )
}

/// Constructor del contenido de un popup (se llama al abrirlo). `liquid`: se abre como
/// gota pegada a la barra (liquid.rs) en vez de con el marco normal.
#[derive(Clone)]
pub struct Content {
    pub make: Rc<dyn Fn(&mut App) -> AnyView>,
    pub liquid: bool,
}

impl Content {
    pub fn new(f: impl Fn(&mut App) -> AnyView + 'static) -> Self {
        Content { make: Rc::new(f), liquid: false }
    }

    pub fn liquid(self) -> Self {
        Content { liquid: true, ..self }
    }
}

/// Contenido de texto simple (varias líneas).
pub fn text(f: impl Fn() -> String + 'static) -> Content {
    Content::new(move |cx| cx.new(|_| Text(f().into())).into())
}

struct Text(SharedString);

impl Render for Text {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .children(self.0.lines().map(|l| div().child(SharedString::from(l.to_string()))))
    }
}

#[derive(Default)]
struct Popups {
    tooltip: Option<AnyWindowHandle>,
    /// Se incrementa en cada cambio de hover: descarta tooltips que llegan tarde.
    generation: u64,
    /// Módulo (dirección de su Rect) dueño del tooltip actual o pendiente.
    owner: usize,
    menu: Option<(&'static str, AnyWindowHandle)>,
    /// Módulo del tooltip que se ve y si está fijado (clic).
    shown_owner: usize,
    pinned: bool,
    /// Barra y bandeja, para abrir el panel sin clic (atajo: `gpui-shell panel …`).
    bar: Option<AnyWindowHandle>,
    tray: Option<Rect>,
}

impl Global for Popups {}

fn state(cx: &mut App) -> &mut Popups {
    if !cx.has_global::<Popups>() {
        cx.set_global(Popups::default());
    }
    cx.global_mut::<Popups>()
}

fn close(handle: AnyWindowHandle, cx: &mut App) {
    // El panel se recoge con su animación y se elimina solo al terminar.
    if let Some(panel) = handle.downcast::<crate::panel::Panel>() {
        let _ = panel.update(cx, |p, _, cx| p.close(cx));
        return;
    }
    if let Some(drop) = handle.downcast::<crate::liquid::Liquid>() {
        let _ = drop.update(cx, |l, _, cx| l.close(cx));
        return;
    }
    let _ = handle.update(cx, |_, window, _| window.remove_window());
}

/// Marco común: fondo, borde y fuente del tema; ajusta la ventana a su contenido.
struct Frame {
    content: AnyView,
}

impl Render for Frame {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.global::<Theme>();
        div().size_full().child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .p(px(8.))
                .bg(t.bg)
                .border_1()
                .border_color(t.border())
                .rounded(px(6.))
                .font_family(crate::bar::FONT)
                .text_size(px(12.))
                .font_weight(FontWeight::BOLD)
                .text_color(t.fg)
                .whitespace_nowrap()
                .child(self.content.clone())
                .child(
                    canvas(
                        |b, window, _| {
                            let want = size(b.size.width.ceil(), b.size.height.ceil());
                            let have = window.viewport_size();
                            if (want.width - have.width).abs() > px(0.5)
                                || (want.height - have.height).abs() > px(0.5)
                            {
                                window.resize(want);
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .size_full(),
                ),
        )
    }
}

/// Abre un popup bajo `anchor` (rectángulo en la ventana `parent`).
fn open(
    parent: AnyWindowHandle,
    anchor: Bounds<Pixels>,
    bar_h: Pixels,
    guess: Size<Pixels>,
    grab: bool,
    content: Content,
    cx: &mut App,
) -> gpui::Task<anyhow::Result<AnyWindowHandle>> {
    if content.liquid {
        return crate::liquid::open(parent, anchor, bar_h, guess, grab, content, cx);
    }
    let task = cx.open_window(
        WindowOptions {
            titlebar: None,
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: point(px(0.), px(0.)),
                size: guess,
            })),
            focus: grab,
            app_id: Some("gpui-shell".to_string()),
            window_background: WindowBackgroundAppearance::Transparent,
            kind: WindowKind::AnchoredPopup(PopupOptions {
                parent,
                anchor_rect: anchor,
                anchor: PopupAnchor::Bottom,
                gravity: PopupGravity::Bottom,
                constraint_adjustment: PopupConstraintAdjustment::SLIDE_X
                    | PopupConstraintAdjustment::FLIP_Y,
                // popup_gap = 4 en ironbar.
                offset: point(px(0.), px(4.)),
                grab,
            }),
            ..Default::default()
        },
        move |_, cx| {
            let content = (content.make)(cx);
            cx.new(|_| Frame { content })
        },
    );
    cx.spawn(async move |_| Ok(task.await?.into()))
}

const TOOLTIP_DELAY: Duration = Duration::from_millis(400);

/// Hover sobre un módulo: true = programa el tooltip, false = lo cierra. Los
/// líquidos (calendario) son interactivos: siguen abiertos mientras el puntero esté
/// sobre el módulo o sobre ellos.
pub fn hover(hovered: bool, rect: &Rect, content: &Content, window: &Window, cx: &mut App) {
    let id = Rc::as_ptr(rect) as usize;
    let s = state(cx);
    if hovered {
        // Ya se ve el suyo (p. ej. Hyprland manda salir/entrar al mapear el popup).
        if s.tooltip.is_some() && s.shown_owner == id {
            s.owner = id;
            return;
        }
        // Con uno fijado no aparecen otros.
        if s.pinned {
            return;
        }
        s.owner = id;
        s.generation += 1;
        if let Some(old) = s.tooltip.take() {
            close(old, cx);
        }
        // Con un menú abierto no se muestran tooltips.
        let menu = state(cx).menu;
        if menu.is_some_and(|(_, h)| alive(h, cx)) {
            return;
        }
        show(rect, content, window, TOOLTIP_DELAY, false, cx);
    } else {
        // Al pasar de un módulo a otro, el "salí" del anterior puede llegar después
        // del "entré" del nuevo: solo el dueño puede cancelar su tooltip.
        if s.owner != id {
            return;
        }
        s.owner = 0;
        let shown = s.tooltip.is_some() && s.shown_owner == id;
        // Fijado, o líquido ya visible (se puede bajar el ratón hasta él): lo decide
        // la comprobación periódica de `show`.
        if s.pinned || (shown && content.liquid) {
            return;
        }
        s.generation += 1;
        if let Some(old) = s.tooltip.take() {
            close(old, cx);
        }
    }
}

/// Clic en un módulo con tooltip líquido: lo fija (no se cierra al apartar el ratón);
/// otro clic lo cierra.
pub fn pin(rect: &Rect, content: &Content, window: &Window, cx: &mut App) {
    let id = Rc::as_ptr(rect) as usize;
    let s = state(cx);
    if s.tooltip.is_some() && s.shown_owner == id {
        if s.pinned {
            close_all(cx);
        } else {
            s.pinned = true;
        }
        return;
    }
    close_all(cx);
    let s = state(cx);
    s.owner = id;
    s.pinned = true;
    show(rect, content, window, Duration::ZERO, true, cx);
}

/// Abre el tooltip de `rect` tras `delay` y, mientras se ve, comprueba cada 150 ms
/// que el puntero sigue sobre el módulo o sobre el propio tooltip (los eventos de
/// hover no son fiables cuando aparece un popup: a veces falta el último "salir").
fn show(rect: &Rect, content: &Content, window: &Window, delay: Duration, pinned: bool, cx: &mut App) {
    let id = Rc::as_ptr(rect) as usize;
    let generation = state(cx).generation;
    let (parent, anchor, content) = (window.window_handle(), rect.get(), content.clone());
    let bar_h = window.viewport_size().height;
    cx.spawn(async move |cx| {
        if !delay.is_zero() {
            cx.background_executor().timer(delay).await;
        }
        let task = cx.update(|cx| {
            (state(cx).generation == generation)
                .then(|| open(parent, anchor, bar_h, size(px(200.), px(24.)), false, content, cx))
        });
        let Some(task) = task else { return };
        let Ok(handle) = task.await else { return };
        let shown = cx.update(|cx| {
            let s = state(cx);
            if s.generation == generation {
                s.tooltip = Some(handle);
                s.shown_owner = id;
                s.pinned = pinned;
                true
            } else {
                close(handle, cx);
                false
            }
        });
        let mut misses = 0;
        while shown {
            cx.background_executor().timer(Duration::from_millis(150)).await;
            let over = cx.update(|cx| {
                if state(cx).generation != generation {
                    return None;
                }
                if state(cx).pinned {
                    return Some(true);
                }
                let on_module = parent
                    .update(cx, |_, window, _| {
                        // Solo la horizontal: sobre la barra, la vertical siempre vale.
                        let x = window.mouse_position().x;
                        window.is_window_hovered() && x >= anchor.left() && x <= anchor.right()
                    })
                    .unwrap_or(false);
                let on_tooltip = handle.update(cx, |_, window, _| window.is_window_hovered()).unwrap_or(false);
                Some(on_module || on_tooltip)
            });
            match over {
                Some(true) => misses = 0,
                // Dos fallos seguidos: un margen para cruzar del módulo al tooltip.
                Some(false) if misses < 1 => misses += 1,
                Some(false) => {
                    cx.update(|cx| {
                        let s = state(cx);
                        if s.generation == generation {
                            s.generation += 1;
                            s.owner = 0;
                            s.shown_owner = 0;
                            if let Some(h) = s.tooltip.take() {
                                close(h, cx);
                            }
                        }
                    });
                    break;
                }
                None => break,
            }
        }
    })
    .detach();
}

fn alive(handle: AnyWindowHandle, cx: &mut App) -> bool {
    handle.update(cx, |_, _, _| ()).is_ok()
}

/// Cierra tooltip y menú (clic en la barra fuera del módulo del menú).
pub fn close_all(cx: &mut App) {
    let s = state(cx);
    s.generation += 1;
    s.pinned = false;
    s.shown_owner = 0;
    let (tooltip, menu) = (s.tooltip.take(), s.menu.take());
    for h in tooltip.into_iter().chain(menu.map(|(_, h)| h)) {
        close(h, cx);
    }
}

/// Depuración: destruye el menú abierto sin animación, como hace gpui cuando el
/// compositor cierra un popup con grab (popup_done).
pub fn debug_destroy_menu(cx: &mut App) {
    if let Some((_, h)) = state(cx).menu.take() {
        let _ = h.update(cx, |_, window, _| window.remove_window());
    }
}

fn open_panel(parent: AnyWindowHandle, tray: Bounds<Pixels>, bar: Size<Pixels>, view: View, cx: &mut App) {
    let task = crate::panel::open(parent, tray, bar, view, cx);
    cx.spawn(async move |cx| {
        if let Ok(handle) = task.await {
            cx.update(|cx| state(cx).menu = Some(("panel", handle)));
        }
    })
    .detach();
}

fn open_panel_view(cx: &mut App) -> Option<gpui::WindowHandle<Panel>> {
    let menu = state(cx).menu;
    menu.filter(|(k, h)| *k == "panel" && alive(*h, cx))
        .and_then(|(_, h)| h.downcast::<Panel>())
}

/// Clic (mouse down) en la bandeja: abre el panel de control, o lo cierra si ya estaba
/// abierto.
pub fn toggle_panel(rect: &Rect, window: &Window, cx: &mut App) {
    let was_open = open_panel_view(cx).is_some();
    close_all(cx);
    if !was_open {
        open_panel(window.window_handle(), rect.get(), window.viewport_size(), View::Main, cx);
    }
}

pub fn register_bar(bar: AnyWindowHandle, cx: &mut App) {
    state(cx).bar = Some(bar);
}

/// La ventana de la barra (para colgar popups sin clic: notificaciones).
pub fn bar(cx: &mut App) -> Option<AnyWindowHandle> {
    state(cx).bar
}

pub fn register_tray(tray: Rect, cx: &mut App) {
    state(cx).tray = Some(tray);
}

/// Atajo de teclado: abre el panel en `view`; si ya está abierto en esa vista lo cierra
/// y si está en otra, cambia de vista.
pub fn command_panel(view: View, cx: &mut App) {
    if let Some(handle) = open_panel_view(cx) {
        let current = handle.update(cx, |p, _, _| p.view()).ok();
        if current == Some(view) {
            close_all(cx);
        } else {
            let _ = handle.update(cx, |p, _, cx| p.open_view(view, cx));
        }
        return;
    }
    close_all(cx);
    let (Some(bar), tray) = (state(cx).bar, state(cx).tray.clone()) else { return };
    let tray = tray.map(|r| r.get()).unwrap_or_default();
    let Ok(size) = bar.update(cx, |_, window, _| window.viewport_size()) else { return };
    open_panel(bar, tray, size, view, cx);
}
