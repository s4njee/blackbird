//! Peers tab (plan E7.3, frame 2a in E24.5): a sortable, virtualized list of two-line
//! peer rows with ban and disconnect.

use std::ops::Range;

use blackbird_core::rows::PeerRow;
use blackbird_core::{Action, format};
use gpui::{
    AnyElement, Context, IntoElement, MouseButton, MouseDownEvent, ParentElement, SharedString,
    Styled, Window, div, prelude::*, px, uniform_list,
};
use mkit::context_menu::MenuItem;

use super::{DetailPane, PeerCol};
use crate::theme::{Palette, palette};
use crate::ui::{mono, numerals};

/// The sort chips over the two-line rows.
const SORTS: &[(PeerCol, &str)] = &[
    (PeerCol::Down, "Down"),
    (PeerCol::Up, "Up"),
    (PeerCol::Progress, "Progress"),
    (PeerCol::Client, "Client"),
    (PeerCol::Address, "Address"),
    (PeerCol::Downloaded, "Downloaded"),
    (PeerCol::Uploaded, "Uploaded"),
];

/// Frame 2a's two-line peer rows.
const PEER_ROW: f32 = 46.;

const FLAGS_HELP: &str = "E encrypted · O obfuscated · I incoming · S snubbed · P preferred · U unwanted. rtorrent doesn't report choke or interest state.";

/// A peer's flag letters.
pub fn flags(p: &PeerRow) -> String {
    [
        (p.encrypted, 'E'),
        (p.obfuscated, 'O'),
        (p.incoming, 'I'),
        (p.snubbed, 'S'),
        (p.preferred, 'P'),
        (p.unwanted, 'U'),
    ]
    .iter()
    .filter(|(on, _)| *on)
    .map(|(_, c)| *c)
    .collect()
}

pub fn address(p: &PeerRow) -> String {
    if p.address.contains(':') {
        format!("[{}]:{}", p.address, p.port)
    } else {
        format!("{}:{}", p.address, p.port)
    }
}

impl DetailPane {
    pub(super) fn sort_peers(&mut self) {
        let (col, desc) = self.peer_sort;
        let peers = &self.peers;
        let mut order: Vec<usize> = (0..peers.len()).collect();
        order.sort_by(|&a, &b| {
            let (a, b) = (&peers[a], &peers[b]);
            let o = match col {
                PeerCol::Address => address(a).cmp(&address(b)),
                PeerCol::Client => a.client.cmp(&b.client),
                PeerCol::Progress => a.progress_percent.cmp(&b.progress_percent),
                PeerCol::Down => a.down_rate.cmp(&b.down_rate),
                PeerCol::Up => a.up_rate.cmp(&b.up_rate),
                PeerCol::Downloaded => a.down_total.cmp(&b.down_total),
                PeerCol::Uploaded => a.up_total.cmp(&b.up_total),
            };
            let o = if desc { o.reverse() } else { o };
            o.then_with(|| a.id.cmp(&b.id))
        });
        self.peer_order = order;
    }

    fn peer_header_click(&mut self, col: PeerCol, cx: &mut Context<Self>) {
        let numeric = !matches!(col, PeerCol::Address | PeerCol::Client);
        self.peer_sort = if self.peer_sort.0 == col {
            (col, !self.peer_sort.1)
        } else {
            (col, numeric)
        };
        self.sort_peers();
        cx.notify();
    }

    pub(super) fn peers_tab(&mut self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        if self.peers_for != self.focused {
            return div()
                .p(px(12.))
                .text_color(p.text_muted)
                .child("Loading peers…")
                .into_any_element();
        }
        let mut header = div()
            .flex()
            .flex_wrap()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .px(px(16.))
            .py(px(8.))
            .border_b_1()
            .border_color(p.border)
            .text_size(px(11.))
            .text_color(p.text_muted)
            .child("Sort")
            .child(div().w(px(2.)));
        for &(col, title) in SORTS {
            let on = col == self.peer_sort.0;
            let arrow = match (on, self.peer_sort.1) {
                (true, true) => " ↓",
                (true, false) => " ↑",
                _ => "",
            };
            let hover = p.control_hover;
            header = header.child(
                div()
                    .id(SharedString::from(format!("peer-hdr-{title}")))
                    .debug_selector(move || format!("peer-hdr-{title}"))
                    .px(px(6.))
                    .h(px(20.))
                    .flex()
                    .items_center()
                    .rounded(px(4.))
                    .cursor_pointer()
                    .when(on, |d| d.bg(p.control_hover).text_color(p.text))
                    .when(!on, move |d| d.hover(move |s| s.bg(hover)))
                    .on_click(cx.listener(move |this, _, _, cx| this.peer_header_click(col, cx)))
                    .child(format!("{title}{arrow}")),
            );
        }
        let n = self.peer_order.len();
        let body: AnyElement = if n == 0 {
            div()
                .p(px(12.))
                .text_color(p.text_muted)
                .child("No connected peers.")
                .into_any_element()
        } else {
            uniform_list("peers", n, cx.processor(Self::peer_rows))
                .flex_1()
                .w_full()
                .track_scroll(&self.peer_scroll)
                .into_any_element()
        };
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .text_size(px(12.))
            .child(header)
            .child(body)
            .child(
                div()
                    .id("peers-footer")
                    .flex_none()
                    .px(px(16.))
                    .py(px(4.))
                    .border_t_1()
                    .border_color(p.border)
                    .text_size(px(11.))
                    .text_color(p.text_muted)
                    .tooltip(|_, cx| cx.new(|_| crate::ui::TooltipView(FLAGS_HELP.into())).into())
                    .child(format!(
                        "{n} peer{}{}",
                        if n == 1 { "" } else { "s" },
                        // Attribution, as the databases' licences ask.
                        self.geoip
                            .as_ref()
                            .map(|g| format!(" · countries: {}", g.source))
                            .unwrap_or_default()
                    )),
            )
            .into_any_element()
    }

    fn peer_rows(
        &mut self,
        range: Range<usize>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let p = palette(cx);
        range
            .filter_map(|i| {
                let peer = self.peers.get(*self.peer_order.get(i)?)?.clone();
                let selected = self.peer_sel.contains(&peer.id);
                let id = peer.id.clone();
                let country = self.geoip.as_ref().and_then(|g| {
                    g.country(&peer.address)
                        .map(|c| format!("{} {c} · ", crate::geoip::flag(&c)))
                });
                let tip: SharedString = format!(
                    "Downloaded {} · Uploaded {} · {}",
                    format::bytes(peer.down_total),
                    format::bytes(peer.up_total),
                    if peer.encrypted { "encrypted" } else { "plain" }
                )
                .into();
                let flags = flags(&peer);
                let right2 = if flags.is_empty() {
                    format!("{}%", peer.progress_percent)
                } else {
                    format!("{}% · {flags}", peer.progress_percent)
                };
                let (down_c, up_c, muted) = if selected {
                    (p.accent_text, p.accent_text, p.accent_text)
                } else {
                    (p.accent_bright, p.rate_up, p.text_muted)
                };
                let row = div()
                    .id(("peer", i))
                    .w_full()
                    .h(px(PEER_ROW))
                    .px(px(16.))
                    .flex()
                    .flex_col()
                    .justify_center()
                    .gap(px(2.))
                    .border_b_1()
                    .border_color(p.divider)
                    .when(selected, |d| d.bg(p.accent).text_color(p.accent_text))
                    .tooltip(move |_, cx| cx.new(|_| crate::ui::TooltipView(tip.clone())).into())
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener({
                            let id = id.clone();
                            move |this, ev: &MouseDownEvent, _, cx| {
                                if ev.modifiers.secondary() {
                                    if !this.peer_sel.remove(&id) {
                                        this.peer_sel.insert(id.clone());
                                    }
                                } else {
                                    this.peer_sel = [id.clone()].into();
                                }
                                cx.notify();
                            }
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            if !this.peer_sel.contains(&id) {
                                this.peer_sel = [id.clone()].into();
                            }
                            this.peer_menu(ev, window, cx);
                        }),
                    )
                    .child(
                        numerals(div())
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                mono(div())
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(address(&peer)),
                            )
                            .when(peer.up_rate > 0, |d| {
                                d.child(
                                    div()
                                        .flex_none()
                                        .text_color(up_c)
                                        .child(format!("↑ {}", format::rate(peer.up_rate))),
                                )
                            })
                            .child(
                                div()
                                    .flex_none()
                                    .text_color(if peer.down_rate > 0 { down_c } else { muted })
                                    .child(format::rate(peer.down_rate)),
                            ),
                    )
                    .child(
                        numerals(div())
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .text_size(px(11.))
                            .text_color(muted)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(format!(
                                        "{}{}",
                                        country.unwrap_or_default(),
                                        peer.client
                                    )),
                            )
                            .child(div().flex_none().child(right2)),
                    );
                Some(row.into_any_element())
            })
            .collect()
    }

    fn peer_menu(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let n = self.peer_sel.len();
        let many = if n > 1 {
            format!(" ({n})")
        } else {
            String::new()
        };
        let items = vec![
            MenuItem::new(
                "copy",
                if n > 1 {
                    "Copy addresses"
                } else {
                    "Copy address"
                },
            ),
            MenuItem::new("disconnect", format!("Disconnect{many}")),
            MenuItem::new("ban", format!("Ban{many}")),
        ];
        self.open_menu(items, ev.position, window, cx, |this, id, cx| {
            let ids: Vec<String> = this.peer_sel.iter().cloned().collect();
            match id.as_str() {
                "copy" => {
                    let text = this
                        .peers
                        .iter()
                        .filter(|p| this.peer_sel.contains(&p.id))
                        .map(address)
                        .collect::<Vec<_>>()
                        .join("\n");
                    this.copy(text, cx);
                }
                "disconnect" => this.send(Action::DisconnectPeers(ids)),
                "ban" => this.send(Action::BanPeers(ids)),
                _ => {}
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_and_addresses() {
        let p = PeerRow {
            address: "2001:db8::1".into(),
            port: 6881,
            encrypted: true,
            incoming: true,
            ..Default::default()
        };
        assert_eq!(flags(&p), "EI");
        assert_eq!(address(&p), "[2001:db8::1]:6881");
        let p = PeerRow {
            address: "203.0.113.5".into(),
            port: 51413,
            snubbed: true,
            ..Default::default()
        };
        assert_eq!(
            (flags(&p).as_str(), address(&p).as_str()),
            ("S", "203.0.113.5:51413")
        );
    }
}
