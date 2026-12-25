//! Volumen de la salida por defecto (PipeWire vía wpctl).
//! No sondea: reacciona a `pactl subscribe`. Clic: silenciar; rueda: ±5% (tope 100%).

use crate::{source::watch, widgets::{run, status}};
use gpui::{
    Context, IntoElement, Render, ScrollDelta, ScrollEvent, Window, div, prelude::*,
};
use std::{
    io::{BufRead, BufReader},
    os::unix::process::CommandExt,
    process::{Command, Stdio},
    time::Duration,
};

/// None = silenciado o sin salida.
fn volume() -> Option<u32> {
    let out = crate::source::output("wpctl", &["get-volume", "@DEFAULT_AUDIO_SINK@"])?;
    if out.contains("MUTED") {
        return None;
    }
    let v: f32 = out.trim().strip_prefix("Volume: ")?.split_whitespace().next()?.parse().ok()?;
    Some((v * 100.).round() as u32)
}

pub struct Volume {
    pub(crate) pct: Option<u32>,
    /// Desplazamiento acumulado del touchpad (píxeles) hasta completar un paso.
    scroll: f32,
}

impl Volume {
    pub fn new(cx: &mut Context<Self>) -> Self {
        watch(
            cx,
            "vol",
            |tx| loop {
                if tx.unbounded_send(volume()).is_err() {
                    return;
                }
                // pactl muere con este hilo (PDEATHSIG): no quedan huérfanos al cerrar.
                let child = unsafe {
                    Command::new("pactl")
                        .arg("subscribe")
                        .stdout(Stdio::piped())
                        .stderr(Stdio::null())
                        .pre_exec(|| {
                            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                            Ok(())
                        })
                        .spawn()
                };
                let Ok(mut child) = child else {
                    std::thread::sleep(Duration::from_secs(5));
                    continue;
                };
                let stdout = child.stdout.take().expect("stdout");
                for line in BufReader::new(stdout).lines() {
                    let Ok(line) = line else { break };
                    if line.contains("'change' on sink") || line.contains("'change' on server") {
                        if tx.unbounded_send(volume()).is_err() {
                            let _ = child.kill();
                            return;
                        }
                    }
                }
                // pactl terminó (PipeWire reiniciado, etc.): reintentar.
                let _ = child.wait();
                std::thread::sleep(Duration::from_secs(2));
            },
            |this: &mut Self, v, cx| {
                if this.pct != v {
                    this.pct = v;
                    cx.notify();
                }
            },
        );
        Volume { pct: volume(), scroll: 0. }
    }

    fn on_scroll(&mut self, ev: &ScrollEvent, _: &mut Window, _: &mut Context<Self>) {
        self.scroll_by(ev);
    }

    /// Rueda/touchpad -> ±5% por paso (también desde la bandeja).
    pub(crate) fn scroll_by(&mut self, ev: &ScrollEvent) {
        // y > 0 = rueda hacia arriba.
        let steps = match ev.delta {
            ScrollDelta::Lines(p) => p.y.signum() as i32,
            ScrollDelta::Pixels(p) => {
                self.scroll += f32::from(p.y);
                let n = (self.scroll / 20.).trunc();
                self.scroll -= n * 20.;
                n as i32
            }
        };
        if steps != 0 {
            let dir = if steps > 0 { "+" } else { "-" };
            run(&format!(
                "wpctl set-volume -l 1 @DEFAULT_AUDIO_SINK@ {}%{dir}",
                5 * steps.abs()
            ));
        }
    }
}

impl Render for Volume {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let text = match self.pct {
            Some(p) => format!("{p}%"),
            None => "MUTE".into(),
        };
        let mute = |_: &_, _: &mut Window, _: &mut gpui::App| {
            run("wpctl set-mute @DEFAULT_AUDIO_SINK@ toggle")
        };
        div()
            .id("volume")
            .cursor_pointer()
            .on_click(mute)
            .on_mouse_down(gpui::MouseButton::Right, |_, _, _| {
                run("wpctl set-mute @DEFAULT_AUDIO_SINK@ toggle")
            })
            .on_scroll(cx.listener(Self::on_scroll))
            .child(status("VOL", div().child(text), cx))
    }
}
