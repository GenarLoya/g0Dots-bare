//! gpui-shell — barra superior en GPUI (reemplazo de ironbar).
//!
//! Superficie layer-shell anclada arriba de borde a borde, con namespace "gpui-shell"
//! (Hyprland le aplica blur: ~/.config/hypr/modules/gpui-shell.lua).

mod bar;
mod liquid;
mod modules;
mod net;
mod notify;
mod panel;
mod popup;
mod shared;
mod source;
mod theme;
mod widgets;

use gpui::{
    App, Bounds, Size, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions,
    layer_shell::*, point, prelude::*, px,
};
use gpui_platform::application;

/// Socket de órdenes: `gpui-shell panel [main|wifi|bluetooth]` habla con la barra que
/// está en marcha (atajos de Hyprland).
fn socket_path() -> std::path::PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_else(|| "/tmp".into());
    std::path::PathBuf::from(dir).join("gpui-shell.sock")
}

fn send_command(args: &[String]) -> ! {
    use std::io::Write;
    let line = args.join(" ");
    match std::os::unix::net::UnixStream::connect(socket_path()) {
        Ok(mut s) => {
            let _ = writeln!(s, "{line}");
            std::process::exit(0)
        }
        Err(e) => {
            eprintln!("gpui-shell no está en marcha: {e}");
            std::process::exit(1)
        }
    }
}

/// Escucha órdenes en el socket y las aplica en el hilo de la interfaz.
fn listen(cx: &mut App) {
    use futures::StreamExt;
    use std::io::BufRead;
    let path = socket_path();
    let _ = std::fs::remove_file(&path);
    let Ok(listener) = std::os::unix::net::UnixListener::bind(&path) else {
        log::warn!("no se pudo crear {}", path.display());
        return;
    };
    let (tx, mut rx) = futures::channel::mpsc::unbounded::<String>();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut line = String::new();
            if std::io::BufReader::new(stream).read_line(&mut line).is_ok() {
                let _ = tx.unbounded_send(line.trim().to_string());
            }
        }
    });
    cx.spawn(async move |cx| {
        while let Some(line) = rx.next().await {
            let mut words = line.split_whitespace();
            if words.next() == Some("panel") {
                if let Some(view) = panel::View::parse(words.next().unwrap_or("")) {
                    cx.update(|cx| popup::command_panel(view, cx));
                }
            }
        }
    })
    .detach();
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.is_empty() {
        send_command(&args);
    }
    // Nombres de mes/día del reloj según LC_TIME del entorno.
    unsafe { libc::setlocale(libc::LC_TIME, c"".as_ptr()) };

    application().run(|cx: &mut App| {
        theme::Theme::init(cx);
        cx.set_global(shared::Pins::load());
        net::init(cx);
        notify::init(cx);
        listen(cx);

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
            cx.update(|cx| popup::register_bar(handle.into(), cx));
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
