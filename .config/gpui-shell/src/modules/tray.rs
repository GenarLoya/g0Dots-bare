//! Bandeja (esquina derecha): iconos de red, Bluetooth (si está encendido), volumen y
//! batería en un solo botón, como en Windows. Clic: panel de control desde la
//! esquina. Rueda: volumen.

use super::{bluetooth::Bt, system::NET_OFF};
use crate::{
    popup::{self, Rect},
    shared::Shared,
    source::level,
    theme::Theme,
};
use gpui::{Context, Hsla, IntoElement, MouseButton, Render, ScrollEvent, Window, div, prelude::*, px};

const VOL_ICONS: [&str; 3] = ["\u{F026}", "\u{F027}", "\u{F028}"];
const VOL_MUTED: &str = "\u{F057E}";
pub(crate) const BAT_ICONS: [&str; 11] = [
    "\u{F007A}", "\u{F007A}", "\u{F007B}", "\u{F007C}", "\u{F007D}", "\u{F007E}", "\u{F007F}",
    "\u{F0080}", "\u{F0081}", "\u{F0082}", "\u{F0079}",
];
pub(crate) const BAT_CHG_ICONS: [&str; 11] = [
    "\u{F089C}", "\u{F089C}", "\u{F0086}", "\u{F0087}", "\u{F0088}", "\u{F089D}", "\u{F0089}",
    "\u{F089E}", "\u{F008A}", "\u{F008B}", "\u{F0085}",
];

pub fn volume_icon(pct: Option<u32>) -> &'static str {
    match pct {
        None => VOL_MUTED,
        Some(p) => VOL_ICONS[level(p, 3)],
    }
}

pub fn battery_icon(capacity: u32, charging: bool) -> &'static str {
    let i = level(capacity, 11);
    if charging { BAT_CHG_ICONS[i] } else { BAT_ICONS[i] }
}

pub struct Tray {
    rect: Rect,
}

impl Tray {
    pub fn new(cx: &mut Context<Self>) -> Self {
        // Redibujar cuando cambie cualquiera de los datos que muestra.
        let s = cx.global::<Shared>();
        let (net, bt, vol, bat) = (s.net.clone(), s.bt.clone(), s.vol.clone(), s.bat.clone());
        cx.observe(&net, |_, _, cx| cx.notify()).detach();
        cx.observe(&bt, |_, _, cx| cx.notify()).detach();
        cx.observe(&vol, |_, _, cx| cx.notify()).detach();
        cx.observe(&bat, |_, _, cx| cx.notify()).detach();
        let rect = popup::rect();
        popup::register_tray(rect.clone(), cx);
        Tray { rect }
    }
}

impl Render for Tray {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.global::<Theme>().clone();
        let s = cx.global::<Shared>();
        let net = s.net.read(cx).icon;
        let bt_on = matches!(s.bt.read(cx).state, Bt::On(_));
        let vol = s.vol.read(cx).pct;
        let bat = s.bat.read(cx).state.clone();
        let vol_entity = s.vol.clone();
        let rect = self.rect.clone();
        let hover = Hsla { a: 0.10, ..t.fg };

        let glyph = |g: &'static str, on: bool| {
            div().text_color(if on { t.fg } else { t.gray }).child(g)
        };

        popup::tracked(
            div()
                .id("tray")
                .flex()
                .items_center()
                .gap(px(9.))
                .px(px(8.))
                .h(px(20.))
                .rounded(px(10.))
                .text_size(px(14.))
                .cursor_pointer()
                .hover(move |st| st.bg(hover))
                .child(glyph(net, net != NET_OFF))
                .when(bt_on, |d| d.child(glyph("\u{F00AF}", true)))
                .child(glyph(volume_icon(vol), vol.is_some()))
                .when_some(bat, |d, b| {
                    d.child(glyph(battery_icon(b.capacity, b.status == "Charging"), true))
                })
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    popup::toggle_panel(&rect, window, cx);
                })
                .on_scroll(move |ev: &ScrollEvent, _, cx| {
                    vol_entity.update(cx, |v, _| v.scroll_by(ev));
                }),
            self.rect.clone(),
        )
    }
}
