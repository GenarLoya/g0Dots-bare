//! Calendario del reloj (equivalente al tooltip calendar.sh y al popup GTK de ironbar).
//!
//! Semana de domingo a sábado, días de los meses vecinos en gris, hoy en `cal_today`.
//! Variante de menú: hora con segundos arriba y flechas para cambiar de mes.

use super::clock::{format_tm, now_tm};
use crate::theme::Theme;
use gpui::{Context, IntoElement, Render, SharedString, Window, div, prelude::*, px};
use std::time::Duration;

fn is_leap(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

fn days_in_month(y: i32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if is_leap(y) => 29,
        _ => 28,
    }
}

/// Día de la semana (0 = domingo), algoritmo de Sakamoto.
fn weekday(y: i32, m: u32, d: u32) -> u32 {
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if m < 3 { y - 1 } else { y };
    ((y + y / 4 - y / 100 + y / 400 + T[m as usize - 1] + d as i32).rem_euclid(7)) as u32
}

fn month_title(y: i32, m: u32) -> String {
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    tm.tm_year = y - 1900;
    tm.tm_mon = m as i32 - 1;
    tm.tm_mday = 1;
    format_tm("%B %Y", &tm)
}

/// Inicial del día de la semana según el locale (S M T W T F S).
fn day_initial(wd: u32) -> String {
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    tm.tm_wday = wd as i32;
    format_tm("%a", &tm).chars().next().map(String::from).unwrap_or_default()
}

pub struct Calendar {
    year: i32,
    month: u32,
    /// Solo en el menú: hora con segundos y navegación.
    interactive: bool,
    time: SharedString,
}

impl Calendar {
    pub fn new(interactive: bool, cx: &mut Context<Self>) -> Self {
        let tm = now_tm();
        if interactive {
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    let alive = this.update(cx, |c, cx| {
                        c.time = format_tm("%H:%M:%S", &now_tm()).into();
                        cx.notify();
                    });
                    if alive.is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
        Calendar {
            year: tm.tm_year + 1900,
            month: tm.tm_mon as u32 + 1,
            interactive,
            time: format_tm("%H:%M:%S", &tm).into(),
        }
    }

    fn shift(&mut self, delta: i32, cx: &mut Context<Self>) {
        let idx = self.year * 12 + self.month as i32 - 1 + delta;
        self.year = idx.div_euclid(12);
        self.month = idx.rem_euclid(12) as u32 + 1;
        cx.notify();
    }
}

const CELL: f32 = 26.;

impl Render for Calendar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.global::<Theme>().clone();
        let today = now_tm();
        let (ty, tmo, td) = (today.tm_year + 1900, today.tm_mon as u32 + 1, today.tm_mday as u32);
        let (y, m) = (self.year, self.month);

        // 6 semanas x 7 días, empezando por el domingo anterior (o igual) al día 1.
        let first = weekday(y, m, 1);
        let (py, pm) = if m == 1 { (y - 1, 12) } else { (y, m - 1) };
        let prev_days = days_in_month(py, pm);
        let days = days_in_month(y, m);
        let cells: Vec<(u32, bool, bool)> = (0..42)
            .map(|i| {
                let i = i as i64 - first as i64;
                if i < 0 {
                    ((prev_days as i64 + 1 + i) as u32, false, false)
                } else if i < days as i64 {
                    let d = i as u32 + 1;
                    (d, true, y == ty && m == tmo && d == td)
                } else {
                    ((i - days as i64 + 1) as u32, false, false)
                }
            })
            .collect();
        // Sin la última semana si es entera del mes siguiente.
        let weeks = if cells[35..].iter().all(|c| !c.1) { 5 } else { 6 };

        let cell = || div().w(px(CELL)).flex().justify_center();
        let hover_bg = t.border();
        let arrow = |id: &'static str, glyph: &'static str, delta: i32| {
            div()
                .id(id)
                .px(px(6.))
                .cursor_pointer()
                .rounded(px(3.))
                .hover(move |s| s.bg(hover_bg))
                .child(glyph)
                .on_click(cx.listener(move |this, _, _, cx| this.shift(delta, cx)))
        };

        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .when(self.interactive, |d| {
                d.child(
                    div()
                        .text_size(px(18.))
                        .text_color(t.cal_title)
                        .mb(px(6.))
                        .child(self.time.clone()),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_color(t.cal_header)
                    .mb(px(2.))
                    .when(self.interactive, |d| d.child(arrow("cal-prev", "\u{F0141}", -1)))
                    .child(div().flex_1().flex().justify_center().child(month_title(y, m)))
                    .when(self.interactive, |d| d.child(arrow("cal-next", "\u{F0142}", 1))),
            )
            .child(
                div()
                    .flex()
                    .text_color(t.cal_header)
                    .children((0..7).map(|wd| cell().child(day_initial(wd)))),
            )
            .children((0..weeks).map(|w| {
                div().flex().children(cells[w * 7..w * 7 + 7].iter().map(|&(d, inside, today)| {
                    let c = cell().child(d.to_string());
                    if today {
                        c.text_color(t.cal_today)
                    } else if !inside {
                        c.text_color(t.gray)
                    } else {
                        c
                    }
                }))
            }))
    }
}
