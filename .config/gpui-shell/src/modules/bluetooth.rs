//! Bluetooth: OFF / ON / nº de dispositivos conectados (backend D-Bus, net.rs).
//! Clic: menú de dispositivos de Walker; clic derecho: encender/apagar.

use crate::{
    popup::{self, Content, Rect},
    widgets::{icon, run},
};
use gpui::{Context, IntoElement, MouseButton, Render, Window, div, prelude::*};

#[derive(Clone, PartialEq)]
pub(crate) enum Bt {
    Off,
    On(usize),
}

pub struct Bluetooth {
    pub(crate) state: Bt,
    rect: Rect,
    tooltip: Content,
}

impl Bluetooth {
    pub fn new(cx: &mut Context<Self>) -> Self {
        // Del backend de D-Bus (net.rs): al instante, sin sondear.
        let net = cx.global::<crate::net::NetEntity>().0.clone();
        let from = |n: &crate::net::NetState| if n.bt_on { Bt::On(n.bt_connected()) } else { Bt::Off };
        let state = from(&net.read(cx).state);
        cx.observe(&net, move |this: &mut Self, net, cx| {
            let v = from(&net.read(cx).state);
            if this.state != v {
                this.state = v;
                cx.notify();
            }
        })
        .detach();
        Bluetooth {
            state,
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
