//! Piezas visuales compartidas por los módulos.

use crate::theme::Theme;
use gpui::{
    App, Hsla, IntoElement, ParentElement, PathBuilder, SharedString, Styled,
    canvas, div, point, prelude::*, px,
};
use std::f32::consts::{FRAC_PI_2, TAU};

/// Etiqueta en color de acento ("CPU", "MEM", ...).
pub fn label(text: impl Into<SharedString>, cx: &App) -> impl IntoElement {
    div().text_color(cx.global::<Theme>().accent).child(text.into())
}

/// Anillo de progreso: `pct` 0..=100 en sentido horario desde arriba, en `color`, sobre
/// una pista tenue del mismo color (sustituye a las barras ■━ de status.sh).
pub fn ring(pct: u32, color: Hsla) -> impl IntoElement {
    ring_sized(pct, color, 14., 2.5)
}

/// `ring` con tamaño y grosor a medida (las tarjetas del panel lo usan más grande).
pub fn ring_sized(pct: u32, color: Hsla, size: f32, stroke: f32) -> impl IntoElement {
    let frac = pct.min(100) as f32 / 100.;
    canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            let r = (b.size.width.min(b.size.height) - px(stroke)) / 2.;
            let c = b.center();
            // Arco como polilínea fina (≈ 64 tramos por vuelta): suave a este tamaño.
            let arc = |from: f32, to: f32| {
                let n = (((to - from) * 64.).ceil() as usize).max(2);
                let mut path = PathBuilder::stroke(px(stroke));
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
    .w(px(size))
    .h(px(size))
}

/// Pila: contorno redondeado, relleno según `pct` en `color` y el borne a la derecha.
/// Cargando: un rayo encima. `h` es la altura del cuerpo (el ancho sale de ella).
pub fn battery(pct: u32, charging: bool, color: Hsla, outline: Hsla, h: f32) -> impl IntoElement {
    let w = (h * 2.).round();
    let border = (h / 7.).max(1.);
    let inset = border + 1.;
    let frac = pct.min(100) as f32 / 100.;
    div()
        .flex()
        .items_center()
        .child(
            div()
                .relative()
                .w(px(w))
                .h(px(h))
                .rounded(px(h / 3.5))
                .border(px(border))
                .border_color(outline)
                .child(
                    div()
                        .absolute()
                        .top(px(inset - border))
                        .left(px(inset - border))
                        .bottom(px(inset - border))
                        .w(px((w - 2. * inset) * frac))
                        .rounded(px(h / 6.))
                        .bg(color),
                )
                .when(charging, |d| {
                    d.child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(h * 0.95))
                            .text_color(outline)
                            .child("\u{F140B}"),
                    )
                }),
        )
        // Borne.
        .child(div().w(px(border + 0.5)).h(px(h * 0.4)).rounded_r(px(1.)).bg(outline))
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
