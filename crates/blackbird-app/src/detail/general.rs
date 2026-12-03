//! General tab (plan E7.2): piece map, availability, key/values and the speed chart.

use blackbird_core::detail::{Cell, availability, piece_cells};
use blackbird_core::history::SAMPLES;
use blackbird_core::log::unix_now;
use blackbird_core::{Action, Status, format};
use gpui::{
    Bounds, Context, Hsla, IntoElement, MouseButton, ParentElement, PathBuilder, Pixels, Point,
    SharedString, Styled, Window, canvas, div, fill, point, prelude::*, px, size,
};
use mkit::context_menu::MenuItem;

use super::DetailPane;
use crate::theme::Palette;
use crate::ui::{icon, mono, numerals};

const CELLS: usize = 200;

impl DetailPane {
    pub(super) fn general_tab(
        &mut self,
        p: &Palette,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let store = self.store.read().unwrap();
        let Some(r) = self.focused.and_then(|h| store.id(&h)) else {
            return div().id("general-tab");
        };
        let (h, c) = (*store.hot(r), store.cold(r).clone());
        drop(store);
        let g = self.general.as_ref().filter(|g| g.hash == c.hash);
        let complete = h.has(blackbird_core::store::flag::COMPLETE);

        // Piece map: all present for complete torrents whose bitfield is empty (closed, F5).
        let cells: Option<Vec<Cell>> = g
            .and_then(|g| piece_cells(&g.bitfield, g.size_chunks, CELLS))
            .or_else(|| complete.then(|| vec![Cell::Have; CELLS]));
        let avail = g.and_then(|g| availability(&g.chunks_seen));
        let series = self
            .engine
            .as_ref()
            .and_then(|e| e.history.lock().unwrap().torrent(&c.hash).cloned());
        let (avg_down, avg_up) = series.as_ref().map(|s| s.average()).unwrap_or((0, 0));
        let now = unix_now();
        let dash = || "—".to_owned();
        let seeding = h.status == Status::Seeding;
        let kv: Vec<(&'static str, String)> = vec![
            (
                "Time active",
                if c.started_at > 0 && h.has(blackbird_core::store::flag::STARTED) {
                    format::eta(Some((now - c.started_at).max(0) as u32), false)
                } else {
                    dash()
                },
            ),
            (
                "Downloaded",
                format!("{} / {}", format::bytes(h.completed), format::bytes(h.size)),
            ),
            ("Uploaded", format::bytes(h.up_total)),
            ("Ratio", format::ratio(h.ratio_permille)),
            ("Down speed", speed(h.down_rate, avg_down)),
            ("Up speed", speed(h.up_rate, avg_up)),
            ("ETA", format::eta(h.eta_secs, seeding)),
            (
                "Connections",
                g.map(|g| format!("{} (max {})", g.peers_connected, g.peers_max))
                    .unwrap_or_else(dash),
            ),
            ("Seeds", format::peers(h.seeds, c.swarm_seeds)),
            (
                "Peers",
                format::peers(h.peers.saturating_sub(h.seeds), c.swarm_peers),
            ),
            (
                "Wasted",
                g.map(|g| format::bytes(g.wasted)).unwrap_or_else(dash),
            ),
            (
                "Reannounce",
                g.and_then(|g| g.next_announce)
                    .map(|t| {
                        if t <= now {
                            "now".to_owned()
                        } else {
                            format!("in {}", format::eta(Some((t - now) as u32), false))
                        }
                    })
                    .unwrap_or_else(dash),
            ),
            ("Pieces", {
                let have = g
                    .map(|g| g.completed_chunks.to_string())
                    .unwrap_or_else(dash);
                format!(
                    "{} × {} (have {have})",
                    c.size_chunks,
                    format::bytes(c.chunk_size as u64)
                )
            }),
            ("Added", format::long_date(c.added)),
            ("Completed", format::long_date(c.finished_at)),
            (
                "Status",
                if c.message.is_empty() {
                    h.status.label().to_owned()
                } else {
                    format!("{} — {}", h.status.label(), c.message)
                },
            ),
        ];
        let mut grid = div().flex().flex_wrap().gap_x(px(20.));
        for (k, v) in kv {
            grid = grid.child(kv_row(k, v, p));
        }
        // Copyable rows and the category menu.
        let path = c.directory.to_string();
        let hash = c.hash.to_string();
        let category = c.category.to_string();
        grid = grid
            .child(
                copy_row("Save path", path.clone(), "copy-path", p)
                    .on_click(cx.listener(move |this, _, _, cx| this.copy(path.clone(), cx))),
            )
            .child(
                copy_row("Info hash v1", hash.clone(), "copy-hash", p)
                    .on_click(cx.listener(move |this, _, _, cx| this.copy(hash.clone(), cx))),
            )
            .child(
                kv_row(
                    "Category",
                    if category.is_empty() {
                        "—".into()
                    } else {
                        category.clone()
                    },
                    p,
                )
                .id("detail-category")
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &gpui::MouseDownEvent, window, cx| {
                        this.category_menu(ev.position, window, cx)
                    }),
                ),
            );

        let peak = series.as_ref().map(|s| s.peak()).unwrap_or(0);
        div()
            .id("general-tab")
            .debug_selector(|| "general-tab".into())
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(12.))
            .py(px(8.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .gap(px(16.))
                    .items_center()
                    .child(
                        div()
                            .w(px(84.))
                            .flex_none()
                            .text_color(p.text_muted)
                            .text_size(px(11.))
                            .child("Pieces"),
                    )
                    .child(piece_map(cells, p).flex_1())
                    .child(
                        div()
                            .w(px(84.))
                            .flex_none()
                            .text_color(p.text_muted)
                            .text_size(px(11.))
                            .child("Availability"),
                    )
                    .child(availability_bar(avail, p)),
            )
            .child(
                div()
                    .flex()
                    .gap(px(16.))
                    .child(grid.flex_1().min_w_0())
                    .child(speed_chart(
                        series.map(|s| s.samples().collect()).unwrap_or_default(),
                        peak,
                        p,
                    )),
            )
    }

    /// Set the category from the General tab (E6.7).
    fn category_menu(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let (cats, current) = {
            let store = self.store.read().unwrap();
            let mut cats: Vec<String> = store
                .counts()
                .by_category
                .keys()
                .filter(|c| !c.is_empty())
                .map(|c| c.to_string())
                .collect();
            cats.sort();
            let current = self
                .focused
                .and_then(|h| store.id(&h))
                .map(|r| store.cold(r).category.to_string())
                .unwrap_or_default();
            (cats, current)
        };
        let mut items: Vec<MenuItem> = cats
            .iter()
            .map(|c| MenuItem::new(format!("cat:{c}"), c.clone()).checked(*c == current))
            .collect();
        items.push(MenuItem::new("cat:", "None").checked(current.is_empty()));
        self.open_menu(items, at, window, cx, |this, id, _| {
            if let Some(cat) = id.strip_prefix("cat:") {
                this.send(Action::SetCategory(cat.to_owned()));
            }
        });
    }
}

/// "1.2 MiB/s (avg 900 KiB/s)", or just "—" when idle.
fn speed(now: u64, avg: u64) -> String {
    if now == 0 && avg == 0 {
        "—".into()
    } else {
        format!("{} (avg {})", format::rate(now), format::rate(avg))
    }
}

fn kv_row(k: &'static str, v: String, p: &Palette) -> gpui::Div {
    div()
        .w(px(300.))
        .flex()
        .justify_between()
        .gap(px(8.))
        .h(px(20.))
        .items_center()
        .border_b_1()
        .border_color(p.divider)
        .child(div().text_color(p.text_muted).whitespace_nowrap().child(k))
        .child(
            numerals(div())
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(v),
        )
}

fn copy_row(
    k: &'static str,
    v: String,
    id: &'static str,
    p: &Palette,
) -> gpui::Stateful<gpui::Div> {
    let hover = p.control_hover;
    div()
        .id(id)
        .w(px(300.))
        .flex()
        .gap(px(8.))
        .h(px(20.))
        .items_center()
        .border_b_1()
        .border_color(p.divider)
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .child(div().text_color(p.text_muted).whitespace_nowrap().child(k))
        .child(div().flex_1())
        .child(
            mono(div())
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(v),
        )
        .child(icon("copy", 12., p.text_muted))
}

/// The piece map as one canvas (E7.2): a quad per run of equal cells.
fn piece_map(cells: Option<Vec<Cell>>, p: &Palette) -> gpui::Div {
    let (have, missing) = (p.seeded, p.track);
    let unknown = cells.is_none();
    div()
        .h(px(14.))
        .rounded(px(2.))
        .overflow_hidden()
        .bg(missing)
        .child(
            canvas(
                move |_, _, _| cells,
                move |bounds: Bounds<Pixels>, cells, window, _| {
                    let Some(cells) = cells else { return };
                    let w = f32::from(bounds.size.width) / cells.len() as f32;
                    let mut i = 0;
                    while i < cells.len() {
                        let mut j = i + 1;
                        while j < cells.len() && cells[j] == cells[i] {
                            j += 1;
                        }
                        // Partial cells fade in with the share of their chunks present.
                        let color = match cells[i] {
                            Cell::Have => Some(have),
                            Cell::Partial(pct) => Some(Hsla {
                                a: 0.2 + 0.6 * pct as f32 / 100.,
                                ..have
                            }),
                            Cell::Missing => None,
                        };
                        if let Some(color) = color {
                            let origin = point(bounds.origin.x + px(i as f32 * w), bounds.origin.y);
                            window.paint_quad(fill(
                                Bounds::new(
                                    origin,
                                    size(px((j - i) as f32 * w), bounds.size.height),
                                ),
                                color,
                            ));
                        }
                        i = j;
                    }
                },
            )
            .size_full(),
        )
        .when(unknown, |d| d.opacity(0.5))
}

fn availability_bar(avail: Option<f64>, p: &Palette) -> gpui::Div {
    let frac = avail.map(|a| a.min(1.0) as f32).unwrap_or(0.);
    div()
        .w(px(220.))
        .flex_none()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(
            div().flex_1().h(px(6.)).rounded(px(3.)).bg(p.track).child(
                div()
                    .h_full()
                    .rounded(px(3.))
                    .w(gpui::relative(frac))
                    .bg(p.accent_bright),
            ),
        )
        .child(
            numerals(div()).w(px(44.)).flex().justify_end().child(
                avail
                    .map(|a| format!("{a:.2}"))
                    .unwrap_or_else(|| "—".into()),
            ),
        )
}

/// 5-minute down/up lines with an area under down, gridlines, legend and peak (E7.2).
fn speed_chart(samples: Vec<(u32, u32)>, peak: u32, p: &Palette) -> gpui::Div {
    let (down, up, grid, muted) = (p.accent_bright, p.seeded, p.divider, p.text_muted);
    let area = Hsla { a: 0.18, ..down };
    let legend = |color: Hsla, text: &'static str| {
        div()
            .flex()
            .gap(px(4.))
            .items_center()
            .child(div().size(px(8.)).rounded(px(2.)).bg(color))
            .child(text)
    };
    let label: SharedString = if peak > 0 {
        format!("peak {}", format::rate(peak as u64)).into()
    } else {
        "no traffic in the last 5 minutes".into()
    };
    div()
        .w(px(360.))
        .flex_none()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            div()
                .flex()
                .gap(px(10.))
                .text_size(px(11.))
                .text_color(muted)
                .child(legend(down, "Down"))
                .child(legend(up, "Up"))
                .child(div().flex_1())
                .child(label),
        )
        .child(
            div()
                .h(px(110.))
                .border_1()
                .border_color(grid)
                .rounded(px(4.))
                .child(
                    canvas(
                        move |_, _, _| samples,
                        move |b: Bounds<Pixels>, samples, window, _| {
                            let (x0, y0) = (f32::from(b.origin.x), f32::from(b.origin.y));
                            let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
                            for k in 1..4 {
                                let y = y0 + h * k as f32 / 4.;
                                window.paint_quad(fill(
                                    Bounds::new(point(px(x0), px(y)), size(px(w), px(1.))),
                                    grid,
                                ));
                            }
                            let max = samples.iter().map(|(d, u)| (*d).max(*u)).max().unwrap_or(0);
                            if samples.len() < 2 || max == 0 {
                                return;
                            }
                            let top = max as f32 * 1.15;
                            // Right-aligned: the newest sample is at the right edge.
                            let step = w / (SAMPLES - 1) as f32;
                            let x_of = |k: usize| x0 + w - (samples.len() - 1 - k) as f32 * step;
                            let y_of = |v: u32| y0 + h - (v as f32 / top) * (h - 2.);
                            let pt = |x: f32, y: f32| point(px(x), px(y));
                            let mut fill_path = PathBuilder::fill();
                            fill_path.move_to(pt(x_of(0), y0 + h));
                            for (k, (d, _)) in samples.iter().enumerate() {
                                fill_path.line_to(pt(x_of(k), y_of(*d)));
                            }
                            fill_path.line_to(pt(x_of(samples.len() - 1), y0 + h));
                            fill_path.close();
                            if let Ok(path) = fill_path.build() {
                                window.paint_path(path, area);
                            }
                            for (series, color) in [(0usize, down), (1, up)] {
                                let mut line = PathBuilder::stroke(px(1.5));
                                for (k, s) in samples.iter().enumerate() {
                                    let v = if series == 0 { s.0 } else { s.1 };
                                    let at: Point<Pixels> = pt(x_of(k), y_of(v));
                                    if k == 0 {
                                        line.move_to(at)
                                    } else {
                                        line.line_to(at)
                                    }
                                }
                                if let Ok(path) = line.build() {
                                    window.paint_path(path, color);
                                }
                            }
                        },
                    )
                    .size_full(),
                ),
        )
}
