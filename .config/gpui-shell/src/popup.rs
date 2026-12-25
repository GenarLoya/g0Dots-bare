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

/// Constructor del contenido de un popup (se llama al abrirlo).
pub type Content = Rc<dyn Fn(&mut App) -> AnyView>;

/// Contenido de texto simple (varias líneas).
pub fn text(f: impl Fn() -> String + 'static) -> Content {
    Rc::new(move |cx| cx.new(|_| Text(f().into())).into())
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
    guess: Size<Pixels>,
    grab: bool,
    content: Content,
    cx: &mut App,
) -> gpui::Task<anyhow::Result<AnyWindowHandle>> {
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
            let content = content(cx);
            cx.new(|_| Frame { content })
        },
    );
    cx.spawn(async move |_| Ok(task.await?.into()))
}

const TOOLTIP_DELAY: Duration = Duration::from_millis(400);

/// Hover sobre un módulo: true = programa el tooltip, false = lo cierra.
pub fn hover(hovered: bool, rect: &Rect, content: &Content, window: &Window, cx: &mut App) {
    let id = Rc::as_ptr(rect) as usize;
    let s = state(cx);
    // Al pasar de un módulo a otro, el "salí" del anterior puede llegar después del
    // "entré" del nuevo: solo el dueño puede cancelar su tooltip.
    if !hovered && s.owner != id {
        return;
    }
    s.owner = if hovered { id } else { 0 };
    s.generation += 1;
    let generation = s.generation;
    if let Some(old) = s.tooltip.take() {
        close(old, cx);
    }
    // Con un menú abierto no se muestran tooltips.
    let menu = state(cx).menu;
    if !hovered || menu.is_some_and(|(_, h)| alive(h, cx)) {
        return;
    }
    let (parent, anchor, content) = (window.window_handle(), rect.get(), content.clone());
    cx.spawn(async move |cx| {
        cx.background_executor().timer(TOOLTIP_DELAY).await;
        let task = cx.update(|cx| {
            (state(cx).generation == generation)
                .then(|| open(parent, anchor, size(px(200.), px(24.)), false, content, cx))
        });
        let Some(task) = task else { return };
        let Ok(handle) = task.await else { return };
        cx.update(|cx| {
            if state(cx).generation == generation {
                state(cx).tooltip = Some(handle);
            } else {
                close(handle, cx);
            }
        });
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

fn open_panel(parent: AnyWindowHandle, tray: Bounds<Pixels>, bar: Size<Pixels>, view: View, grab: bool, cx: &mut App) {
    let task = crate::panel::open(parent, tray, bar, view, grab, cx);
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
        open_panel(window.window_handle(), rect.get(), window.viewport_size(), View::Main, true, cx);
    }
}

pub fn register_bar(bar: AnyWindowHandle, cx: &mut App) {
    state(cx).bar = Some(bar);
}

pub fn register_tray(tray: Rect, cx: &mut App) {
    state(cx).tray = Some(tray);
}

/// Atajo de teclado: abre el panel en `view`; si ya está abierto en esa vista lo cierra
/// y si está en otra, cambia de vista. Sin clic no hay grab (ver panel.rs).
pub fn command_panel(view: View, cx: &mut App) {
    if let Some(handle) = open_panel_view(cx) {
        let current = handle.update(cx, |p, _, _| p.view()).ok();
        if current == Some(view) {
            close_all(cx);
        } else {
            let _ = handle.update(cx, |p, _, cx| p.set_view(view, cx));
        }
        return;
    }
    close_all(cx);
    let (Some(bar), tray) = (state(cx).bar, state(cx).tray.clone()) else { return };
    let tray = tray.map(|r| r.get()).unwrap_or_default();
    let Ok(size) = bar.update(cx, |_, window, _| window.viewport_size()) else { return };
    open_panel(bar, tray, size, view, false, cx);
}

/// El panel se ha recreado (para tomar el grab): `handle` es el nuevo.
pub fn replace_menu(key: &'static str, handle: AnyWindowHandle, cx: &mut App) {
    state(cx).menu = Some((key, handle));
}

/// Clic (mouse down) en un módulo con menú: lo abre, o lo cierra si ya estaba abierto.
pub fn toggle_menu(
    key: &'static str,
    rect: &Rect,
    guess: Size<Pixels>,
    content: &Content,
    window: &Window,
    cx: &mut App,
) {
    let menu = state(cx).menu;
    let was_open = menu.is_some_and(|(k, h)| k == key && alive(h, cx));
    close_all(cx);
    if was_open {
        return;
    }
    let task = open(window.window_handle(), rect.get(), guess, true, content.clone(), cx);
    cx.spawn(async move |cx| {
        if let Ok(handle) = task.await {
            cx.update(|cx| state(cx).menu = Some((key, handle)));
        }
    })
    .detach();
}
