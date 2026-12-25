//! gpui-shell — barra superior en GPUI (reemplazo de ironbar).
//!
//! Superficie layer-shell anclada arriba de borde a borde, con namespace "gpui-shell"
//! (Hyprland le aplica blur: ~/.config/hypr/modules/gpui-shell.lua).

mod bar;
mod modules;
mod panel;
mod popup;
mod source;
mod theme;
mod widgets;

use gpui::{
    App, Bounds, Size, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions,
    layer_shell::*, point, prelude::*, px,
};
use gpui_platform::application;

fn main() {
    // Nombres de mes/día del reloj según LC_TIME del entorno.
    unsafe { libc::setlocale(libc::LC_TIME, c"".as_ptr()) };

    application().run(|cx: &mut App| {
        theme::Theme::init(cx);

        let handle = cx.open_window(
            WindowOptions {
                titlebar: None,
                // Ancho 0 + anclaje izquierda/derecha = el compositor la estira de borde a borde.
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: point(px(0.), px(0.)),
                    size: Size::new(px(0.), px(bar::HEIGHT)),
                })),
                app_id: Some("gpui-shell".to_string()),
                window_background: WindowBackgroundAppearance::Transparent,
                kind: WindowKind::LayerShell(LayerShellOptions {
                    namespace: "gpui-shell".to_string(),
                    layer: Layer::Top,
                    anchor: Anchor::TOP | Anchor::LEFT | Anchor::RIGHT,
                    exclusive_zone: Some(px(bar::HEIGHT)),
                    keyboard_interactivity: KeyboardInteractivity::None,
                    ..Default::default()
                }),
                ..Default::default()
            },
            |_, cx| cx.new(bar::Bar::new),
        );

        // Depuración: GPUI_SHELL_DEBUG_PANEL="x0,x1" abre el panel al arrancar como si se
        // hubiera pulsado un módulo entre esas x (para probarlo sin ratón).
        let debug = std::env::var("GPUI_SHELL_DEBUG_PANEL").ok().and_then(|v| {
            let (a, b) = v.split_once(',')?;
            Some((a.trim().parse::<f32>().ok()?, b.trim().parse::<f32>().ok()?))
        });
        cx.spawn(async move |cx| {
            let Ok(handle) = handle.await else { return };
            let Some((x0, x1)) = debug else { return };
            cx.background_executor().timer(std::time::Duration::from_millis(1500)).await;
            let _ = handle.update(cx, |_, window, cx| {
                let rect = popup::rect();
                rect.set(gpui::Bounds::from_corners(point(px(x0), px(0.)), point(px(x1), px(bar::HEIGHT))));
                popup::toggle_panel(&rect, window, cx);
            });
            // GPUI_SHELL_DEBUG_PANEL_KILL=ms: lo destruye tras ese tiempo (simula popup_done).
            if let Some(ms) = std::env::var("GPUI_SHELL_DEBUG_PANEL_KILL").ok().and_then(|v| v.parse().ok()) {
                cx.background_executor().timer(std::time::Duration::from_millis(ms)).await;
                cx.update(popup::debug_destroy_menu);
            }
        })
        .detach();
    });
}
