//! CPU, memoria, batería y red: lectura directa de /proc y /sys (sin procesos externos).
//! Mismos cálculos, intervalos y formato que ~/.config/ironbar/scripts/status.sh.

use crate::{
    popup::{self, Content, Rect},
    source::{level, output, poll},
    theme::Theme,
    widgets::{ring, run, status},
};
use gpui::{Context, IntoElement, Render, Window, div, prelude::*, px};
use std::{fs, time::Duration};

fn row(children: impl IntoIterator<Item = gpui::AnyElement>) -> gpui::Div {
    div().flex().items_center().gap(px(6.)).children(children)
}

// ---------------------------------------------------------------- CPU

pub struct Cpu {
    pct: u32,
}

/// (idle, total) de la primera línea de /proc/stat.
fn cpu_times() -> Option<(u64, u64)> {
    let stat = fs::read_to_string("/proc/stat").ok()?;
    let v: Vec<u64> = stat
        .lines()
        .next()?
        .split_whitespace()
        .skip(1)
        .filter_map(|x| x.parse().ok())
        .collect();
    let idle = v.get(3)? + v.get(4).unwrap_or(&0);
    Some((idle, v.iter().sum()))
}

impl Cpu {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut prev = cpu_times();
        poll(
            cx,
            "cpu",
            Duration::from_secs(2),
            move || {
                let cur = cpu_times();
                let pct = match (prev, cur) {
                    (Some((i1, t1)), Some((i2, t2))) if t2 > t1 => {
                        (100 * ((t2 - t1) - (i2 - i1)) / (t2 - t1)) as u32
                    }
                    _ => 0,
                };
                prev = cur;
                pct
            },
            |this: &mut Self, pct, cx| {
                this.pct = pct;
                cx.notify();
            },
        );
        Cpu { pct: 0 }
    }
}

impl Render for Cpu {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.global::<Theme>();
        let l = level(self.pct, 11);
        status(
            "CPU",
            row([
                ring(self.pct, t.ramp_color(&t.cpu, l)).into_any_element(),
                format!("{}%", self.pct).into_any_element(),
            ]),
            cx,
        )
    }
}

// ---------------------------------------------------------------- Memoria

pub struct Memory {
    /// (% usado, GiB usados)
    used: (u32, f32),
}

fn meminfo() -> (u32, f32) {
    let text = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let field = |name: &str| -> u64 {
        text.lines()
            .find(|l| l.starts_with(name))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|v| v.parse().ok())
            .unwrap_or(0)
    };
    let total = field("MemTotal:");
    let used = total.saturating_sub(field("MemAvailable:"));
    if total == 0 {
        return (0, 0.);
    }
    ((100 * used / total) as u32, used as f32 / 1048576.)
}

impl Memory {
    pub fn new(cx: &mut Context<Self>) -> Self {
        poll(
            cx,
            "mem",
            Duration::from_secs(2),
            || {
                let (pct, gib) = meminfo();
                // Redondeado a lo que se muestra: no redibujar por cambios invisibles.
                (pct, (gib * 10.).round() / 10.)
            },
            |this: &mut Self, v, cx| {
                this.used = v;
                cx.notify();
            },
        );
        Memory { used: meminfo() }
    }
}

impl Render for Memory {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.global::<Theme>();
        let l = level(self.used.0, 11);
        status(
            "MEM",
            row([
                ring(self.used.0, t.ramp_color(&t.mem, l)).into_any_element(),
                format!("{:.1}G", self.used.1).into_any_element(),
            ]),
            cx,
        )
    }
}

// ---------------------------------------------------------------- Batería

#[derive(Clone, PartialEq)]
struct BatState {
    capacity: u32,
    status: String,
}

pub struct Battery {
    state: Option<BatState>,
}

fn battery_dir() -> Option<std::path::PathBuf> {
    let mut dirs: Vec<_> = fs::read_dir("/sys/class/power_supply")
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("BAT")))
        .collect();
    dirs.sort();
    dirs.into_iter().next()
}

fn read_battery(dir: &std::path::Path) -> Option<BatState> {
    let read = |f: &str| fs::read_to_string(dir.join(f)).ok().map(|s| s.trim().to_string());
    Some(BatState {
        capacity: read("capacity")?.parse().ok()?,
        status: read("status")?,
    })
}

impl Battery {
    pub fn new(cx: &mut Context<Self>) -> Self {
        // Sin batería (sobremesa) el módulo no se muestra ni sondea.
        let Some(dir) = battery_dir() else {
            return Battery { state: None };
        };
        let first = read_battery(&dir);
        poll(
            cx,
            "bat",
            Duration::from_secs(5),
            move || read_battery(&dir),
            |this: &mut Self, v, cx| {
                this.state = v;
                cx.notify();
            },
        );
        Battery { state: first }
    }
}

impl Render for Battery {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(s) = &self.state else {
            return div().into_any_element();
        };
        let t = cx.global::<Theme>();
        if s.status == "Full" {
            return status("BAT", div().child("FULL"), cx).into_any_element();
        }
        let l = level(s.capacity, 11);
        let name = if s.status == "Charging" { "BAT+" } else { "BAT" };
        status(
            name,
            row([
                ring(s.capacity, t.ramp_color(&t.bat, l)).into_any_element(),
                format!("{}%", s.capacity).into_any_element(),
            ]),
            cx,
        )
        .into_any_element()
    }
}

// ---------------------------------------------------------------- Red

pub struct Network {
    text: String,
    rect: Rect,
    tooltip: Content,
}

/// Tooltip: "interfaz ip/máscara" de la ruta por defecto (como `ip -br addr`).
fn ip_text() -> String {
    let Some(iface) = default_iface() else {
        return "No connection".into();
    };
    output("ip", &["-br", "addr", "show", "dev", &iface])
        .and_then(|s| {
            let f: Vec<&str> = s.split_whitespace().collect();
            Some(format!("{} {}", f.first()?, f.get(2).unwrap_or(&"")))
        })
        .unwrap_or(iface)
}

/// Interfaz de la ruta por defecto (primera línea de /proc/net/route con destino 0).
fn default_iface() -> Option<String> {
    fs::read_to_string("/proc/net/route")
        .ok()?
        .lines()
        .skip(1)
        .map(|l| l.split_whitespace().collect::<Vec<_>>())
        .find(|f| f.get(1) == Some(&"00000000"))
        .map(|f| f[0].to_string())
}

/// Calidad wifi 0..70 de /proc/net/wireless (None si la interfaz no es wifi).
fn wifi_quality(iface: &str) -> Option<u32> {
    let text = fs::read_to_string("/proc/net/wireless").ok()?;
    text.lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>())
        .find(|f| f.first() == Some(&format!("{iface}:").as_str()))
        .and_then(|f| f.get(2)?.trim_end_matches('.').parse::<f32>().ok())
        .map(|q| q as u32)
}

fn human_rate(bytes_per_s: u64) -> String {
    let units = ["B", "kB", "MB", "GB"];
    let (mut b, mut i) = (bytes_per_s as f64, 0);
    while b >= 1000. && i < 3 {
        b /= 1000.;
        i += 1;
    }
    format!("{b:.1} {}/s", units[i])
}

impl Network {
    pub fn new(cx: &mut Context<Self>) -> Self {
        const EVERY: u64 = 3;
        let mut prev: Option<(String, u64)> = None;
        poll(
            cx,
            "net",
            Duration::from_secs(EVERY),
            move || {
                let Some(iface) = default_iface() else {
                    prev = None;
                    return "OFF".to_string();
                };
                if let Some(q) = wifi_quality(&iface) {
                    prev = None;
                    return format!("{}%", (q * 100 / 70).min(100));
                }
                let rx: u64 = fs::read_to_string(format!("/sys/class/net/{iface}/statistics/rx_bytes"))
                    .ok()
                    .and_then(|s| s.trim().parse().ok())
                    .unwrap_or(0);
                let rate = match &prev {
                    Some((i, p)) if *i == iface => human_rate(rx.saturating_sub(*p) / EVERY),
                    _ => human_rate(0),
                };
                prev = Some((iface, rx));
                rate
            },
            |this: &mut Self, v, cx| {
                this.text = v;
                cx.notify();
            },
        );
        Network {
            text: "—".into(),
            rect: popup::rect(),
            tooltip: popup::text(ip_text),
        }
    }
}

impl Render for Network {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (rect, tooltip) = (self.rect.clone(), self.tooltip.clone());
        popup::tracked(
            div()
                .id("network")
                .cursor_pointer()
                .on_hover(move |h, window, cx| popup::hover(*h, &rect, &tooltip, window, cx))
                .on_click(|_, _, _| run("walker -m menus:wifi"))
                .child(status("NET", div().child(self.text.clone()), cx)),
            self.rect.clone(),
        )
    }
}
