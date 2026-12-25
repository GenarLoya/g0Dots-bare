//! Bluetooth: OFF / ON / nº de dispositivos conectados (bluetoothctl, cada 5 s).
//! Clic: menú de dispositivos de Walker; clic derecho: encender/apagar.

use crate::{
    source::{output, poll},
    widgets::{run, status},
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
}

impl Bluetooth {
    pub fn new(cx: &mut Context<Self>) -> Self {
        poll(cx, "bt", Duration::from_secs(5), read, |this: &mut Self, v, cx| {
            this.state = v;
            cx.notify();
        });
        Bluetooth { state: Bt::Off }
    }
}

impl Render for Bluetooth {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let text = match self.state {
            Bt::Off => "OFF".to_string(),
            Bt::On(0) => "ON".to_string(),
            Bt::On(n) => n.to_string(),
        };
        div()
            .id("bluetooth")
            .cursor_pointer()
            .on_click(|_, _, _| run("walker -m menus:bluetooth"))
            .on_mouse_down(MouseButton::Right, |_, _, _| run("bluetoothctl power toggle"))
            .child(status("BT", div().child(text), cx))
    }
}
