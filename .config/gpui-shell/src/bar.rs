//! La barra: [lanzador][workspaces]      [reloj]      [bt][red][vol][bat][mem][cpu]

use crate::{
    modules::{clock::Clock, launcher::launcher, placeholder},
    theme::Theme,
};
use gpui::{Context, Entity, FontWeight, IntoElement, Render, Window, div, prelude::*, px};

pub const HEIGHT: f32 = 26.;
const FONT: &str = "JetBrainsMono Nerd Font";

pub struct Bar {
    clock: Entity<Clock>,
}

impl Bar {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Bar {
            clock: cx.new(Clock::new),
        }
    }
}

impl Render for Bar {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.global::<Theme>();

        div()
            .size_full()
            .flex()
            .items_center()
            .px(px(4.))
            .bg(t.bar_bg())
            .border_b_1()
            .border_color(t.border())
            .font_family(FONT)
            .text_size(px(12.))
            .font_weight(FontWeight::BOLD)
            .text_color(t.fg)
            // Izquierda y derecha con flex_1: así el reloj queda centrado de verdad,
            // aunque los lados midan distinto.
            .child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .child(launcher(cx))
                    .child(placeholder::workspaces(cx)),
            )
            .child(self.clock.clone())
            .child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_end()
                    .child(placeholder::right(cx)),
            )
    }
}
