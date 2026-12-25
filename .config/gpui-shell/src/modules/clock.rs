//! Reloj del centro: " %H:%M 󰭧 %Y, %d %B - %A" (mismo formato que ironbar).
//! Se redibuja al cambiar el minuto, no cada segundo.

use gpui::{Context, IntoElement, Render, SharedString, Window, div, prelude::*};
use std::{ffi::CString, time::Duration};

const FORMAT: &str = "\u{F017} %H:%M \u{F0B67} %Y, %d %B - %A";

pub struct Clock {
    text: SharedString,
}

impl Clock {
    pub fn new(cx: &mut Context<Self>) -> Self {
        cx.spawn(async move |this, cx| {
            loop {
                // Despierta justo al empezar el minuto siguiente.
                let secs = now_secs();
                let wait = 60 - (secs % 60);
                cx.background_executor()
                    .timer(Duration::from_secs(wait as u64))
                    .await;
                let alive = this.update(cx, |clock, cx| {
                    let text: SharedString = strftime(FORMAT).into();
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
            text: strftime(FORMAT).into(),
        }
    }
}

impl Render for Clock {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().id("clock").child(self.text.clone())
    }
}

fn now_secs() -> i64 {
    unsafe { libc::time(std::ptr::null_mut()) as i64 }
}

/// strftime(3) con la hora local; respeta LC_TIME, como el reloj de ironbar.
pub fn strftime(format: &str) -> String {
    let Ok(fmt) = CString::new(format) else {
        return String::new();
    };
    unsafe {
        let t = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&t, &mut tm).is_null() {
            return String::new();
        }
        let mut buf = [0u8; 256];
        let n = libc::strftime(buf.as_mut_ptr().cast(), buf.len(), fmt.as_ptr(), &tm);
        String::from_utf8_lossy(&buf[..n]).into_owned()
    }
}
