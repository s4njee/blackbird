//! Peers tab (plan E7.3): a sortable, virtualized peer list with ban and disconnect.

use std::ops::Range;

use blackbird_core::rows::PeerRow;
use blackbird_core::{Action, format};
use gpui::{
    AnyElement, Context, IntoElement, MouseButton, MouseDownEvent, ParentElement, SharedString,
    Styled, Window, div, prelude::*, px, uniform_list,
};
use mkit::context_menu::MenuItem;

use super::{DetailPane, PeerCol, ROW, cell, head, progress};
use crate::theme::{Palette, palette};
use crate::ui::{mono, numerals};

/// (column, title, width or flexible, right-aligned)
const COLUMNS: &[(Option<PeerCol>, &str, Option<f32>, bool)] = &[
    (Some(PeerCol::Address), "Address", Some(170.), false),
    (None, "Conn", Some(64.), false),
    (Some(PeerCol::Client), "Client", None, false),
    (None, "Flags", Some(64.), false),
    (Some(PeerCol::Progress), "Progress", Some(130.), false),
    (Some(PeerCol::Down), "Down", Some(90.), true),
    (Some(PeerCol::Up), "Up", Some(90.), true),
    (Some(PeerCol::Downloaded), "Downloaded", Some(96.), true),
    (Some(PeerCol::Uploaded), "Uploaded", Some(96.), true),
];

const COUNTRY_W: f32 = 72.;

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
            .flex_none()
            .h(px(ROW))
            .items_center()
            .border_b_1()
            .border_color(p.border);
        for &(col, title, width, right) in COLUMNS {
            let arrow = match col {
                Some(c) if c == self.peer_sort.0 => {
                    if self.peer_sort.1 {
                        " ↓"
                    } else {
                        " ↑"
                    }
                }
                _ => "",
            };
            let mut h = head(title, width, right, p)
                .debug_selector(move || format!("peer-hdr-{title}"))
                .id(SharedString::from(format!("peer-hdr-{title}")));
            if title == "Flags" {
                h = h.tooltip(|_, cx| cx.new(|_| crate::ui::TooltipView(FLAGS_HELP.into())).into());
            }
            if let Some(c) = col {
                h = h
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.peer_header_click(c, cx)));
            }
            header = header.child(h.child(arrow));
            if title == "Address" && self.geoip.is_some() {
                header = header.child(head("Country", Some(COUNTRY_W), false, p));
            }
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
                    .flex_none()
                    .px(px(8.))
                    .py(px(2.))
                    .border_t_1()
                    .border_color(p.border)
                    .text_size(px(11.))
                    .text_color(p.text_muted)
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
                let conn = format!("BT{}", if peer.encrypted { " · enc" } else { "" });
                let row = div()
                    .id(("peer", i))
                    .w_full()
                    .flex()
                    .h(px(ROW))
                    .items_center()
                    .when(i % 2 == 1, |d| d.bg(p.zebra))
                    .when(selected, |d| d.bg(p.accent).text_color(p.accent_text))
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
                    .child(mono(cell(address(&peer), COLUMNS[0].2, false)))
                    .children(self.geoip.as_ref().map(|g| {
                        let text = g
                            .country(&peer.address)
                            .map(|c| format!("{} {c}", crate::geoip::flag(&c)))
                            .unwrap_or_default();
                        cell(text, Some(COUNTRY_W), false)
                    }))
                    .child(cell(conn, COLUMNS[1].2, false).text_color(p.text_muted))
                    .child(cell(peer.client.clone(), None, false))
                    .child(mono(cell(flags(&peer), COLUMNS[3].2, false)))
                    .child(progress(
                        peer.progress_percent as f32 / 100.,
                        p.accent_bright,
                        130.,
                        &p,
                    ))
                    .child(numerals(cell(
                        format::rate(peer.down_rate),
                        COLUMNS[5].2,
                        true,
                    )))
                    .child(numerals(cell(
                        format::rate(peer.up_rate),
                        COLUMNS[6].2,
                        true,
                    )))
                    .child(numerals(cell(
                        format::bytes(peer.down_total),
                        COLUMNS[7].2,
                        true,
                    )))
                    .child(numerals(cell(
                        format::bytes(peer.up_total),
                        COLUMNS[8].2,
                        true,
                    )));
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
