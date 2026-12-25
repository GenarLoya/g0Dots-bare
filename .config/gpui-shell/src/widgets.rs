//! Piezas visuales compartidas por los módulos.

use crate::theme::Theme;
use gpui::{
    App, Hsla, IntoElement, ParentElement, PathBuilder, SharedString, Styled,
    canvas, div, point, px,
};
use std::f32::consts::{FRAC_PI_2, TAU};

/// Etiqueta en color de acento ("CPU", "MEM", ...).
pub fn label(text: impl Into<SharedString>, cx: &App) -> impl IntoElement {
    div().text_color(cx.global::<Theme>().accent).child(text.into())
}

/// Anillo de progreso: `pct` 0..=100 en sentido horario desde arriba, en `color`, sobre
/// una pista tenue del mismo color (sustituye a las barras ■━ de status.sh).
pub fn ring(pct: u32, color: Hsla) -> impl IntoElement {
    const SIZE: f32 = 14.;
    const STROKE: f32 = 2.5;
    let frac = pct.min(100) as f32 / 100.;
    canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            let r = (b.size.width.min(b.size.height) - px(STROKE)) / 2.;
            let c = b.center();
            // Arco como polilínea fina (≈ 64 tramos por vuelta): suave a este tamaño.
            let arc = |from: f32, to: f32| {
                let n = (((to - from) * 64.).ceil() as usize).max(2);
                let mut path = PathBuilder::stroke(px(STROKE));
                for i in 0..=n {
                    let a = (from + (to - from) * i as f32 / n as f32) * TAU - FRAC_PI_2;
                    let pt = point(c.x + r * a.cos(), c.y + r * a.sin());
                    if i == 0 { path.move_to(pt) } else { path.line_to(pt) }
                }
                path.build().ok()
            };
            if let Some(track) = arc(0., 1.) {
                window.paint_path(track, Hsla { a: color.a * 0.25, ..color });
            }
            if frac > 0. {
                if let Some(fill) = arc(0., frac) {
                    window.paint_path(fill, color);
                }
            }
        },
    )
    .w(px(SIZE))
    .h(px(SIZE))
}

/// Módulo de solo icono (red, bluetooth): acento si está activo, gris si no.
pub fn icon(glyph: &'static str, on: bool, cx: &App) -> impl IntoElement {
    let t = cx.global::<Theme>();
    div()
        .px(px(2.))
        .text_size(px(14.))
        .text_color(if on { t.accent } else { t.gray })
        .child(glyph)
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
