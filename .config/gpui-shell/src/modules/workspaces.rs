//! Workspaces de Hyprland por IPC: eventos de .socket2.sock y consultas a .socket.sock.
//!
//! Solo los del monitor de la barra (como `all_monitors = false` en ironbar), ordenados
//! por id, sin los especiales. Clic: ir a ese workspace.

use crate::{source::watch, theme::Theme};
use gpui::{Context, IntoElement, Render, SharedString, Window, div, prelude::*, px};
use serde::Deserialize;
use std::{
    collections::HashSet,
    io::{BufRead, BufReader, Read, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    time::Duration,
};

fn socket_dir() -> Option<PathBuf> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")?;
    let sig = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
    Some(PathBuf::from(runtime).join("hypr").join(sig))
}

/// Petición a .socket.sock (lo mismo que `hyprctl`); Hyprland cierra tras responder.
pub fn request(cmd: &str) -> Option<String> {
    let mut s = UnixStream::connect(socket_dir()?.join(".socket.sock")).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    s.write_all(cmd.as_bytes()).ok()?;
    let mut out = String::new();
    s.read_to_string(&mut out).ok()?;
    Some(out)
}

fn query<T: for<'de> Deserialize<'de>>(what: &str) -> Option<T> {
    serde_json::from_str(&request(&format!("j/{what}"))?).ok()
}

#[derive(Deserialize)]
struct WsJson {
    id: i64,
    name: String,
    monitor: String,
}

#[derive(Deserialize)]
struct MonJson {
    name: String,
    focused: bool,
    #[serde(rename = "activeWorkspace")]
    active_workspace: WsRef,
}

#[derive(Deserialize)]
struct WsRef {
    id: i64,
}

#[derive(Deserialize)]
struct ClientJson {
    address: String,
    workspace: WsRef,
}

#[derive(Clone, PartialEq, Default)]
pub struct State {
    list: Vec<(i64, SharedString)>,
    /// Workspace visible en el monitor de la barra.
    active: i64,
    urgent: HashSet<i64>,
}

/// Lee el estado actual. `monitor` = monitor de la barra.
fn snapshot(monitor: &str, urgent: &HashSet<i64>) -> Option<State> {
    let mut list: Vec<WsJson> = query("workspaces")?;
    list.retain(|w| w.id > 0 && w.monitor == monitor);
    list.sort_by_key(|w| w.id);
    let mons: Vec<MonJson> = query("monitors")?;
    let mon = mons.iter().find(|m| m.name == monitor)?;
    Some(State {
        list: list.into_iter().map(|w| (w.id, w.name.into())).collect(),
        active: mon.active_workspace.id,
        urgent: urgent.clone(),
    })
}

/// Hilo: escucha eventos y manda un `State` nuevo cuando algo relevante cambia.
fn listen(tx: crate::source::Tx<State>) {
    // La barra se abre en el monitor con el foco al arrancar.
    let monitor = loop {
        if let Some(m) = query::<Vec<MonJson>>("monitors")
            .and_then(|ms| ms.into_iter().find(|m| m.focused))
        {
            break m.name;
        }
        std::thread::sleep(Duration::from_secs(1));
    };
    let mut urgent: HashSet<i64> = HashSet::new();
    let mut last = State::default();
    let send = |urgent: &mut HashSet<i64>, last: &mut State| -> bool {
        let Some(s) = snapshot(&monitor, urgent) else { return true };
        // Al visitar un workspace urgente deja de serlo.
        if urgent.remove(&s.active) {
            return send_state(&tx, State { urgent: urgent.clone(), ..s }, last);
        }
        send_state(&tx, s, last)
    };

    loop {
        if !send(&mut urgent, &mut last) {
            return;
        }
        let Some(stream) = socket_dir()
            .and_then(|d| UnixStream::connect(d.join(".socket2.sock")).ok())
        else {
            std::thread::sleep(Duration::from_secs(1));
            continue;
        };
        for line in BufReader::new(stream).lines() {
            let Ok(line) = line else { break };
            let (event, data) = line.split_once(">>").unwrap_or((&line, ""));
            match event {
                "workspacev2" | "createworkspacev2" | "destroyworkspacev2" | "moveworkspacev2"
                | "renameworkspace" | "focusedmonv2" | "monitoradded" | "monitorremoved" => {}
                "urgent" => {
                    let addr = format!("0x{data}");
                    if let Some(c) = query::<Vec<ClientJson>>("clients")
                        .and_then(|cs| cs.into_iter().find(|c| c.address == addr))
                    {
                        urgent.insert(c.workspace.id);
                    }
                }
                _ => continue,
            }
            if !send(&mut urgent, &mut last) {
                return;
            }
        }
        // Socket cerrado (Hyprland recargado/reiniciado): reconectar.
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// Manda `s` si difiere del último. false = la barra se cerró.
fn send_state(tx: &crate::source::Tx<State>, s: State, last: &mut State) -> bool {
    if s == *last {
        return true;
    }
    *last = s.clone();
    tx.unbounded_send(s).is_ok()
}

pub struct Workspaces {
    state: State,
}

impl Workspaces {
    pub fn new(cx: &mut Context<Self>) -> Self {
        watch(cx, "hyprland", listen, |this: &mut Self, s, cx| {
            this.state = s;
            cx.notify();
        });
        Workspaces { state: State::default() }
    }
}

impl Render for Workspaces {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.global::<Theme>();
        let (accent, green, red, bg) = (t.accent, t.green, t.red, t.bg);
        div()
            .flex()
            .items_center()
            .gap(px(2.))
            .mx(px(5.))
            .children(self.state.list.iter().map(|(id, name)| {
                let id = *id;
                let ws = div()
                    .id(("ws", id as usize))
                    .px(px(7.))
                    .py(px(1.))
                    .rounded(px(2.))
                    .cursor_pointer()
                    .child(name.clone())
                    .hover(move |s| s.bg(green).text_color(bg))
                    .on_click(move |_, _, _| {
                        std::thread::spawn(move || {
                            request(&format!("dispatch hl.dsp.focus({{ workspace = {id} }})"))
                        });
                    });
                if self.state.urgent.contains(&id) {
                    ws.bg(red).text_color(bg)
                } else if id == self.state.active {
                    ws.bg(accent).text_color(bg)
                } else {
                    ws
                }
            }))
    }
}
