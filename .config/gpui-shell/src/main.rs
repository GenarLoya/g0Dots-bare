//! gpui-shell — barra superior en GPUI (reemplazo de ironbar).
//!
//! Superficie layer-shell anclada arriba de borde a borde, con namespace "gpui-shell"
//! (Hyprland le aplica blur: ~/.config/hypr/modules/gpui-shell.lua).

mod bar;
mod modules;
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

        cx.open_window(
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
        )
        .detach_and_log_err(cx);
    });
}
