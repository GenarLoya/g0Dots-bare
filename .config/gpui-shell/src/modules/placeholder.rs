//! Marcadores estáticos de los módulos de la fase 2 (workspaces, BT, NET, VOL, BAT,
//! MEM, CPU). Ya usan el tema y los widgets definitivos; solo faltan los datos.

use crate::{
    theme::Theme,
    widgets::{segments, status},
};
use gpui::{App, IntoElement, ParentElement, Styled, div, px};

pub fn workspaces(cx: &App) -> impl IntoElement {
    let t = cx.global::<Theme>();
    div()
        .flex()
        .items_center()
        .gap(px(2.))
        .mx(px(5.))
        .children((1..=4).map(|n| {
            let ws = div().px(px(7.)).py(px(1.)).rounded(px(2.)).child(n.to_string());
            match n {
                1 => ws.bg(t.accent).text_color(t.bg),
                _ => ws.opacity(0.35),
            }
        }))
}

pub fn right(cx: &App) -> impl IntoElement {
    let t = cx.global::<Theme>();
    let level = 3; // ejemplo: ~30%
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .child(status("BT", div().child("—"), cx))
        .child(status("NET", div().child("—"), cx))
        .child(status("VOL", div().child("—"), cx))
        .child(status(
            "MEM",
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(segments(level, t.ramp_color(&t.mem, level)))
                .child("—"),
            cx,
        ))
        .child(status(
            "CPU",
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(segments(level, t.ramp_color(&t.cpu, level)))
                .child("—"),
            cx,
        ))
}
