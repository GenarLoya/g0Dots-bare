//! Estado compartido entre la barra, la bandeja y el panel de control.
//!
//! - `Shared`: las entidades de los módulos (una sola fuente de datos por cosa).
//! - `Pins`: qué estadísticas se muestran fijadas en la barra. Se guarda en
//!   $XDG_STATE_HOME/gpui-shell/pins.json (estado de la máquina, no versionado).

use crate::modules::{
    audio::Volume,
    bluetooth::Bluetooth,
    system::{Battery, Cpu, Memory, Network},
};
use gpui::{App, Entity, Global};
use std::path::PathBuf;

pub struct Shared {
    pub cpu: Entity<Cpu>,
    pub mem: Entity<Memory>,
    pub bat: Entity<Battery>,
    pub vol: Entity<Volume>,
    pub net: Entity<Network>,
    pub bt: Entity<Bluetooth>,
}

impl Global for Shared {}

/// Estadísticas que se pueden fijar, en el orden en que aparecen en la barra.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stat {
    Vol,
    Bat,
    Mem,
    Cpu,
}

impl Stat {
    pub const ALL: [Stat; 4] = [Stat::Vol, Stat::Bat, Stat::Mem, Stat::Cpu];

    fn key(self) -> &'static str {
        match self {
            Stat::Vol => "vol",
            Stat::Bat => "bat",
            Stat::Mem => "mem",
            Stat::Cpu => "cpu",
        }
    }
}

#[derive(Default)]
pub struct Pins(Vec<Stat>);

impl Global for Pins {}

fn pins_path() -> PathBuf {
    std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/state")
        })
        .join("gpui-shell/pins.json")
}

impl Pins {
    pub fn load() -> Self {
        let keys: Vec<String> = std::fs::read_to_string(pins_path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        Pins(Stat::ALL.into_iter().filter(|s| keys.iter().any(|k| k == s.key())).collect())
    }

    pub fn is_pinned(cx: &App, stat: Stat) -> bool {
        cx.global::<Pins>().0.contains(&stat)
    }

    /// Fijadas, en el orden de la barra.
    pub fn pinned(cx: &App) -> Vec<Stat> {
        let pins = &cx.global::<Pins>().0;
        Stat::ALL.into_iter().filter(|s| pins.contains(s)).collect()
    }

    pub fn toggle(cx: &mut App, stat: Stat) {
        let pins = &mut cx.global_mut::<Pins>().0;
        if let Some(i) = pins.iter().position(|s| *s == stat) {
            pins.remove(i);
        } else {
            pins.push(stat);
        }
        let keys: Vec<&str> = pins.iter().map(|s| s.key()).collect();
        let path = pins_path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Err(e) = std::fs::write(&path, serde_json::to_string(&keys).unwrap_or_default()) {
            eprintln!("gpui-shell: no pude guardar {}: {e}", path.display());
        }
        cx.refresh_windows();
    }
}
