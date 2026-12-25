//! Bluetooth: OFF / ON / nº de dispositivos conectados (bluetoothctl, cada 5 s).
//! Clic: menú de dispositivos de Walker; clic derecho: encender/apagar.

use crate::{
    popup::{self, Content, Rect},
    source::{output, poll},
    widgets::{icon, run},
};
use gpui::{Context, IntoElement, MouseButton, Render, Window, div, prelude::*};
use std::time::Duration;

#[derive(Clone, PartialEq)]
enum Bt {
    Off,
    On(usize),
}

fn read() -> Bt {
    let powered = output("bluetoothctl", &["show"])
        .is_some_and(|s| s.lines().any(|l| l.trim() == "Powered: yes"));
    if !powered {
        return Bt::Off;
    }
    let n = output("bluetoothctl", &["devices", "Connected"])
        .map(|s| s.lines().filter(|l| l.starts_with("Device")).count())
        .unwrap_or(0);
    Bt::On(n)
}

pub struct Bluetooth {
    state: Bt,
    rect: Rect,
    tooltip: Content,
}

impl Bluetooth {
    pub fn new(cx: &mut Context<Self>) -> Self {
        poll(cx, "bt", Duration::from_secs(5), read, |this: &mut Self, v, cx| {
            this.state = v;
            cx.notify();
        });
        Bluetooth {
            state: Bt::Off,
            rect: popup::rect(),
            tooltip: popup::text(|| "Click: devices · Right click: on/off".into()),
        }
    }
}

impl Render for Bluetooth {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Apagado / encendido / con algún dispositivo conectado.
        let (glyph, on) = match self.state {
            Bt::Off => ("\u{F00B2}", false),
            Bt::On(0) => ("\u{F00AF}", true),
            Bt::On(_) => ("\u{F00B1}", true),
        };
        let (rect, tooltip) = (self.rect.clone(), self.tooltip.clone());
        popup::tracked(
            div()
                .id("bluetooth")
                .cursor_pointer()
                .on_hover(move |h, window, cx| popup::hover(*h, &rect, &tooltip, window, cx))
                .on_mouse_down(MouseButton::Left, {
                    let rect = self.rect.clone();
                    move |_, window, cx| {
                        cx.stop_propagation();
                        popup::toggle_panel(&rect, window, cx);
                    }
                })
                .on_mouse_down(MouseButton::Right, |_, _, _| run("bluetoothctl power toggle"))
                .child(icon(glyph, on, cx)),
            self.rect.clone(),
        )
    }
}
