//! La barra: [lanzador][workspaces]      [reloj]      [estadísticas fijadas][bandeja]
//!
//! La bandeja abre el panel de control (crate::panel); las estadísticas solo salen en
//! la barra si se fijan desde el panel (crate::shared::Pins).

use crate::{
    modules::{
        audio::Volume,
        bluetooth::Bluetooth,
        clock::Clock,
        launcher::launcher,
        system::{Battery, Cpu, Memory, Network},
        tray::Tray,
        workspaces::Workspaces,
    },
    shared::{Pins, Shared, Stat},
    theme::Theme,
};
use gpui::{
    AnyElement, AnyView, Context, WeakEntity, FontWeight, IntoElement, Pixels, Render, Window, canvas, div,
    prelude::*, px,
};
use std::{cell::Cell, rc::Rc};

pub const HEIGHT: f32 = 26.;
pub const FONT: &str = "JetBrainsMono Nerd Font";

pub struct Bar {
    workspaces: AnyView,
    clock: AnyView,
    tray: AnyView,
    /// Ancho natural (medido en el frame anterior) de cada lado.
    left_w: Rc<Cell<Pixels>>,
    right_w: Rc<Cell<Pixels>>,
}

/// Envuelve el contenido de un lado en una caja de ancho natural y mide ese ancho tras
/// el layout. Si cambió, guarda el valor y pide otro frame. Con ese ancho como `min_w`
/// el lado nunca se encoge por debajo de su contenido.
fn measured(
    content: impl IntoElement,
    width: Rc<Cell<Pixels>>,
    bar: WeakEntity<Bar>,
) -> AnyElement {
    div()
        .relative()
        .flex_none()
        .flex()
        .items_center()
        .child(content)
        .child(
            canvas(
                move |bounds, _, cx| {
                    if width.get() != bounds.size.width {
                        width.set(bounds.size.width);
                        // La vista de la barra está en caché: hay que marcarla sucia.
                        let _ = bar.update(cx, |_, cx| cx.notify());
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_full(),
        )
        .into_any_element()
}

impl Bar {
    pub fn new(cx: &mut Context<Self>) -> Self {
        // Una sola entidad por fuente de datos, compartida con la bandeja y el panel.
        let shared = Shared {
            cpu: cx.new(Cpu::new),
            mem: cx.new(Memory::new),
            bat: cx.new(Battery::new),
            vol: cx.new(Volume::new),
            net: cx.new(Network::new),
            bt: cx.new(Bluetooth::new),
        };
        cx.set_global(shared);
        Bar {
            workspaces: cx.new(Workspaces::new).into(),
            clock: cx.new(Clock::new).into(),
            tray: cx.new(Tray::new).into(),
            left_w: Rc::new(Cell::new(px(0.))),
            right_w: Rc::new(Cell::new(px(0.))),
        }
    }
}

impl Render for Bar {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bar = cx.entity().downgrade();
        // Derecha: las estadísticas fijadas y, al final, la bandeja.
        let s = cx.global::<Shared>();
        let mut right: Vec<AnyView> = Pins::pinned(cx)
            .into_iter()
            .map(|stat| match stat {
                Stat::Vol => s.vol.clone().into(),
                Stat::Bat => s.bat.clone().into(),
                Stat::Mem => s.mem.clone().into(),
                Stat::Cpu => s.cpu.clone().into(),
            })
            .collect();
        right.push(self.tray.clone());
        let t = cx.global::<Theme>();

        div()
            .size_full()
            .flex()
            .items_center()
            .px(px(4.))
            .bg(t.bar_bg())
            .border_b_1()
            .border_color(t.border())
            .font_family(FONT)
            .text_size(px(12.))
            .font_weight(FontWeight::BOLD)
            .text_color(t.fg)
            // Un clic en cualquier parte de la barra cierra los popups abiertos (los
            // módulos con menú paran la propagación para gestionar el suyo).
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| crate::popup::close_all(cx))
            .on_mouse_down(gpui::MouseButton::Right, |_, _, cx| crate::popup::close_all(cx))
            // Sin saltos de línea: así el ancho mínimo de cada lado es su contenido.
            .whitespace_nowrap()
            // Izquierda y derecha con flex_1: el reloj queda centrado; si un lado no cabe
            // en su mitad, su min_w (medido) lo impide y empuja al reloj (CenterBox de GTK).
            .child(
                div()
                    .flex_1()
                    .min_w(self.left_w.get())
                    .flex()
                    .items_center()
                    .child(measured(
                        div()
                            .flex()
                            .items_center()
                            .pr(px(12.))
                            .child(launcher(cx))
                            .child(self.workspaces.clone()),
                        self.left_w.clone(),
                        bar.clone(),
                    )),
            )
            .child(div().flex_none().child(self.clock.clone()))
            .child(
                div()
                    .flex_1()
                    .min_w(self.right_w.get())
                    .flex()
                    .items_center()
                    .justify_end()
                    .child(measured(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            // Separación mínima con el reloj cuando este lado lo empuja.
                            .pl(px(12.))
                            .pr(px(4.))
                            .children(right),
                        self.right_w.clone(),
                        bar,
                    )),
            )
    }
}
