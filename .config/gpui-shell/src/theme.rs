//! Colores de la barra.
//!
//! Por defecto, la paleta Aura. Si existe ~/.config/gpui-shell/colors.json (lo genera
//! ~/.config/scripts/theme.py en modo "auto", no versionado) sus valores la reemplazan.
//! El archivo se vigila: al cambiar o desaparecer se recarga y se redibuja la barra.

use gpui::{App, Global, Hsla, Rgba};
use serde::Deserialize;
use std::{
    path::PathBuf,
    time::{Duration, SystemTime},
};

/// Segmentos de las barras ■━ (CPU, MEM, BAT): 11 colores, uno por nivel 0..=10.
/// `None` = color de texto normal.
pub type Ramp = Vec<Option<Hsla>>;

#[derive(Clone, Debug)]
pub struct Theme {
    pub bg: Hsla,
    pub fg: Hsla,
    pub gray: Hsla,
    pub accent: Hsla,
    pub green: Hsla,
    pub orange: Hsla,
    pub pink: Hsla,
    pub blue: Hsla,
    pub red: Hsla,
    pub cal_title: Hsla,
    pub cal_header: Hsla,
    pub cal_today: Hsla,
    pub cpu: Ramp,
    pub mem: Ramp,
    pub bat: Ramp,
}

impl Global for Theme {}

/// colors.json tal como lo escribe theme.py. Todo opcional: lo que falte queda en Aura.
#[derive(Deserialize, Default)]
struct ThemeFile {
    bg: Option<String>,
    fg: Option<String>,
    gray: Option<String>,
    accent: Option<String>,
    green: Option<String>,
    orange: Option<String>,
    pink: Option<String>,
    blue: Option<String>,
    red: Option<String>,
    cal_title: Option<String>,
    cal_header: Option<String>,
    cal_today: Option<String>,
    cpu: Option<Vec<String>>,
    mem: Option<Vec<String>>,
    bat: Option<Vec<String>>,
}

/// "#rrggbb", "rrggbb" o "" (= None).
fn hex(s: &str) -> Option<Hsla> {
    let s = s.trim().trim_start_matches('#');
    if s.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(s, 16).ok()?;
    Some(gpui::rgb(v).into())
}

fn c(s: &str) -> Hsla {
    hex(s).expect("color Aura inválido")
}

fn ramp(list: &[&str]) -> Ramp {
    list.iter().map(|s| hex(s)).collect()
}

impl Default for Theme {
    /// Aura: los mismos valores que ironbar/style.css y status.sh.
    fn default() -> Self {
        Theme {
            bg: c("15141b"),
            fg: c("edecee"),
            gray: c("6d6d6d"),
            accent: c("a277ff"),
            green: c("61ffca"),
            orange: c("ffca85"),
            pink: c("f694ff"),
            blue: c("82e2ff"),
            red: c("ff6767"),
            cal_title: c("ffead3"),
            cal_header: c("ffcc66"),
            cal_today: c("ff6699"),
            cpu: ramp(&[
                "", "", "f694ff", "e986ff", "d878ff", "c56aff", "b25cff", "a277ff", "9169ff",
                "805bff", "6f4dff",
            ]),
            mem: ramp(&[
                "", "", "ffb0b0", "ff9a9a", "ff8484", "ff7676", "ff6e6e", "ff6767", "f65f5f",
                "e65757", "d64f4f",
            ]),
            bat: ramp(&[
                "82e2ff", "82e2ff", "6fd4f0", "5cc6e1", "49b8d2", "36aac3", "269cb4", "168ea5",
                "0a8096", "037287", "016478",
            ]),
        }
    }
}

impl Theme {
    pub fn path() -> PathBuf {
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config"));
        config.join("gpui-shell").join("colors.json")
    }

    /// Aura + lo que haya en colors.json (si existe y es válido).
    pub fn load() -> Self {
        let mut t = Theme::default();
        let Ok(text) = std::fs::read_to_string(Self::path()) else {
            return t;
        };
        let f: ThemeFile = match serde_json::from_str(&text) {
            Ok(f) => f,
            Err(e) => {
                eprintln!("gpui-shell: colors.json inválido ({e}); uso Aura");
                return t;
            }
        };
        let set = |dst: &mut Hsla, src: &Option<String>| {
            if let Some(v) = src.as_deref().and_then(hex) {
                *dst = v;
            }
        };
        set(&mut t.bg, &f.bg);
        set(&mut t.fg, &f.fg);
        set(&mut t.gray, &f.gray);
        set(&mut t.accent, &f.accent);
        set(&mut t.green, &f.green);
        set(&mut t.orange, &f.orange);
        set(&mut t.pink, &f.pink);
        set(&mut t.blue, &f.blue);
        set(&mut t.red, &f.red);
        set(&mut t.cal_title, &f.cal_title);
        set(&mut t.cal_header, &f.cal_header);
        set(&mut t.cal_today, &f.cal_today);
        let set_ramp = |dst: &mut Ramp, src: &Option<Vec<String>>| {
            if let Some(v) = src.as_ref().filter(|v| v.len() == 11) {
                *dst = v.iter().map(|s| hex(s)).collect();
            }
        };
        set_ramp(&mut t.cpu, &f.cpu);
        set_ramp(&mut t.mem, &f.mem);
        set_ramp(&mut t.bat, &f.bat);
        t
    }

    /// Color del segmento para un nivel 0..=10 (None -> texto normal).
    pub fn ramp_color(&self, ramp: &Ramp, level: usize) -> Hsla {
        ramp.get(level.min(10)).copied().flatten().unwrap_or(self.fg)
    }

    /// Fondo de la barra: bg al 80% (como `alpha(@bg, 0.8)`).
    pub fn bar_bg(&self) -> Hsla {
        Hsla { a: 0.8, ..self.bg }
    }

    pub fn border(&self) -> Hsla {
        Rgba { r: 1., g: 1., b: 1., a: 0.1 }.into()
    }

    /// Carga el tema como global y vigila colors.json (sondeo de mtime cada segundo:
    /// theme.py reemplaza el archivo con rename, así que basta con mirar si cambia).
    pub fn init(cx: &mut App) {
        cx.set_global(Theme::load());
        cx.spawn(async move |cx| {
            let stamp = || std::fs::metadata(Theme::path()).and_then(|m| m.modified()).ok();
            let mut last: Option<SystemTime> = stamp();
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let now = stamp();
                if now != last {
                    last = now;
                    cx.update(|cx| {
                        cx.set_global(Theme::load());
                        cx.refresh_windows();
                    });
                }
            }
        })
        .detach();
    }
}
