//! Piezas visuales compartidas por los módulos.

use crate::theme::Theme;
use gpui::{App, Hsla, IntoElement, ParentElement, SharedString, Styled, div, px};

/// Etiqueta en color de acento ("CPU", "MEM", ...).
pub fn label(text: impl Into<SharedString>, cx: &App) -> impl IntoElement {
    div().text_color(cx.global::<Theme>().accent).child(text.into())
}

/// Barra de 10 segmentos (equivalente a ■■■━━━━━━━ de status.sh): `filled` llenos de
/// 0..=10, todos del mismo `color`.
pub fn segments(filled: usize, color: Hsla) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(px(1.))
        .children((0..10).map(move |i| {
            let on = i < filled;
            div()
                .w(px(5.))
                .h(if on { px(6.) } else { px(2.) })
                .bg(color)
        }))
}

/// Módulo "etiqueta + valor" de la derecha.
pub fn status(name: &'static str, value: impl IntoElement, cx: &App) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .child(label(name, cx))
        .child(value)
}

/// Lanza un comando de shell desacoplado de la barra (sin zombis ni herencia de sesión).
pub fn run(cmd: &str) {
    match std::process::Command::new("setsid")
        .args(["-f", "sh", "-c", cmd])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        // `setsid -f` sale en cuanto bifurca: esperarlo en un hilo evita el zombi.
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
        }
        Err(e) => eprintln!("gpui-shell: no pude lanzar `{cmd}`: {e}"),
    }
}
