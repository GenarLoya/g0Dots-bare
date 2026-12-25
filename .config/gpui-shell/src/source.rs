//! Fuentes de datos de los módulos.
//!
//! Cada fuente corre en su propio hilo del sistema (puede bloquear: leer un socket,
//! esperar a `pactl subscribe`, dormir entre sondeos) y manda valores por un canal;
//! en el hilo de GPUI se aplican a la entidad del módulo, que solo se redibuja si el
//! valor cambió. Al cerrarse la barra el canal se rompe y el hilo termina.

use futures::{StreamExt, channel::mpsc};
use gpui::Context;
use std::time::Duration;

pub type Tx<T> = mpsc::UnboundedSender<T>;

/// Lanza `producer` en un hilo y aplica cada valor que mande con `apply`.
pub fn watch<E: 'static, T: Send + 'static>(
    cx: &mut Context<E>,
    name: &str,
    producer: impl FnOnce(Tx<T>) + Send + 'static,
    apply: impl Fn(&mut E, T, &mut Context<E>) + 'static,
) {
    let (tx, mut rx) = mpsc::unbounded();
    // Al liberarse la entidad se cierra el canal: el hilo lo ve (`is_closed`) y termina.
    let closer = tx.clone();
    cx.on_release(move |_, _| closer.close_channel()).detach();
    std::thread::Builder::new()
        .name(format!("gpui-shell-{name}"))
        .spawn(move || producer(tx))
        .expect("no se pudo crear el hilo");
    cx.spawn(async move |this, cx| {
        while let Some(v) = rx.next().await {
            if this.update(cx, |e, cx| apply(e, v, cx)).is_err() {
                break;
            }
        }
    })
    .detach();
}

/// Sondeo: llama a `read` cada `every` y manda el valor solo cuando cambia.
pub fn poll<E: 'static, T: Send + Clone + PartialEq + 'static>(
    cx: &mut Context<E>,
    name: &str,
    every: Duration,
    mut read: impl FnMut() -> T + Send + 'static,
    apply: impl Fn(&mut E, T, &mut Context<E>) + 'static,
) {
    watch(
        cx,
        name,
        move |tx| {
            let mut last: Option<T> = None;
            loop {
                // La entidad ya no existe (p. ej. el panel se cerró): el hilo termina.
                if tx.is_closed() {
                    return;
                }
                let v = read();
                if last.as_ref() != Some(&v) {
                    if tx.unbounded_send(v.clone()).is_err() {
                        return;
                    }
                    last = Some(v);
                }
                std::thread::sleep(every);
            }
        },
        apply,
    );
}

/// Salida estándar de un comando (None si falla).
pub fn output(cmd: &str, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new(cmd).args(args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Nivel 0..n-1 de un porcentaje, igual que el `icon_index` de status.sh / waybar.
pub fn level(pct: u32, n: u32) -> usize {
    (pct * n / 100).min(n - 1) as usize
}
