//! Reloj del centro: " %H:%M 󰭧 %Y, %d %B - %A" (mismo formato que ironbar).
//! Se redibuja al cambiar el minuto, no cada segundo.
//! Hover: calendario del mes. Clic: hora con segundos + calendario navegable.

use super::calendar::Calendar;
use crate::popup::{self, Content, Rect};
use gpui::{
    Context, IntoElement, MouseButton, Render, SharedString, Window, div, prelude::*, px, size,
};
use std::{ffi::CString, rc::Rc, time::Duration};

const FORMAT: &str = "\u{F017} %H:%M \u{F0B67} %Y, %d %B - %A";

pub struct Clock {
    text: SharedString,
    rect: Rect,
    tooltip: Content,
    menu: Content,
}

impl Clock {
    pub fn new(cx: &mut Context<Self>) -> Self {
        cx.spawn(async move |this, cx| {
            loop {
                // Despierta justo al empezar el minuto siguiente.
                let wait = 60 - (now_secs() % 60);
                cx.background_executor()
                    .timer(Duration::from_secs(wait as u64))
                    .await;
                let alive = this.update(cx, |clock, cx| {
                    let text: SharedString = format_tm(FORMAT, &now_tm()).into();
                    if text != clock.text {
                        clock.text = text;
                        cx.notify();
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();

        Clock {
            text: format_tm(FORMAT, &now_tm()).into(),
            rect: popup::rect(),
            tooltip: Rc::new(|cx| cx.new(|cx| Calendar::new(false, cx)).into()),
            menu: Rc::new(|cx| cx.new(|cx| Calendar::new(true, cx)).into()),
        }
    }
}

impl Render for Clock {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let (r1, r2) = (self.rect.clone(), self.rect.clone());
        let (tooltip, menu) = (self.tooltip.clone(), self.menu.clone());
        popup::tracked(
            div()
                .id("clock")
                .cursor_pointer()
                .child(self.text.clone())
                .on_hover(move |h, window, cx| popup::hover(*h, &r1, &tooltip, window, cx))
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    // Que el clic no llegue a la barra (que cerraría el menú recién abierto).
                    cx.stop_propagation();
                    popup::toggle_menu("clock", &r2, size(px(200.), px(230.)), &menu, window, cx);
                }),
            self.rect.clone(),
        )
    }
}

fn now_secs() -> i64 {
    unsafe { libc::time(std::ptr::null_mut()) as i64 }
}

/// Hora local actual.
pub fn now_tm() -> libc::tm {
    unsafe {
        let t = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        tm
    }
}

/// strftime(3); respeta LC_TIME, como el reloj de ironbar.
pub fn format_tm(format: &str, tm: &libc::tm) -> String {
    let Ok(fmt) = CString::new(format) else {
        return String::new();
    };
    let mut buf = [0u8; 256];
    let n = unsafe { libc::strftime(buf.as_mut_ptr().cast(), buf.len(), fmt.as_ptr(), tm) };
    String::from_utf8_lossy(&buf[..n]).into_owned()
}
