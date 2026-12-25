//! Lanzador: icono que abre Walker.

use crate::widgets::run;
use gpui::{App, IntoElement, ParentElement, Styled, div, prelude::*, px};

pub fn launcher(_cx: &App) -> impl IntoElement {
    div()
        .id("launcher")
        .px(px(3.))
        .cursor_pointer()
        .child("\u{F08C7}")
        .on_click(|_, _, _| run("walker"))
}
