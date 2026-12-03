//! General tab (plan E7.2, frame 2a in E24.5): progress, the piece map, the facts, the
//! speed chart and v1's other facts.

use blackbird_core::detail::{Cell, availability, piece_cells};
use blackbird_core::history::SAMPLES;
use blackbird_core::log::unix_now;
use blackbird_core::store::flag;
use blackbird_core::{Action, Status, format};
use gpui::{
    AnyElement, Bounds, Context, Hsla, IntoElement, MouseButton, ParentElement, PathBuilder,
    Pixels, Point, SharedString, Styled, Window, canvas, div, fill, point, prelude::*, px, size,
};
use mkit::context_menu::MenuItem;

use super::DetailPane;
use crate::theme::Palette;
use crate::ui::{bar_color, icon, label_color, mono, numerals, status_color};

/// Frame 2a's piece map: 48 by 4 cells.
const COLUMNS: usize = 48;
const ROWS: usize = 4;
const CELLS: usize = COLUMNS * ROWS;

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
        let complete = h.has(flag::COMPLETE);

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
        let progress = h.progress();

        // Frame 2a: the share done and the time left, a bar, then the piece map.
        let left = match h.status {
            Status::Seeding => "Seeding".to_owned(),
            _ if complete => "Complete".to_owned(),
            _ => match h.eta_secs {
                Some(s) => format!("{} left", format::eta(Some(s), false)),
                None => "—".to_owned(),
            },
        };
        let top = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                numerals(div())
                    .flex()
                    .justify_between()
                    .child(format!("{} complete", format::percent(progress)))
                    .child(div().text_color(p.text_muted).child(left)),
            )
            .child(
                div().h(px(6.)).rounded(px(3.)).bg(p.track).child(
                    div()
                        .h_full()
                        .rounded(px(3.))
                        .w(gpui::relative(progress.clamp(0., 1.)))
                        .bg(bar_color(h.status, p)),
                ),
            )
            .child(piece_map(
                cells,
                if complete { p.seeded } else { p.progress },
                p,
            ));

        // The design's facts.
        let path = c.directory.to_string();
        let hash = c.hash.to_string();
        let category = c.category.to_string();
        let rate = |v: u64, color: Hsla| {
            numerals(div())
                .text_color(if v > 0 { color } else { p.text_dim })
                .child(format::rate(v))
                .into_any_element()
        };
        let label_text = if category.is_empty() {
            "—".to_owned()
        } else {
            category.clone()
        };
        let label_fg = if category.is_empty() {
            p.text_dim
        } else {
            label_color(&category, p)
        };
        let mut facts = div()
            .flex()
            .flex_col()
            .child(fact(
                "Status",
                div()
                    .text_color(status_color(h.status, p))
                    .child(h.status.label())
                    .into_any_element(),
                p,
            ))
            .child(fact_text(
                "Downloaded",
                format!(
                    "{} of {}",
                    format::bytes(h.completed),
                    format::bytes(h.size)
                ),
                p,
            ))
            .child(fact("Down rate", rate(h.down_rate, p.accent_bright), p))
            .child(fact("Up rate", rate(h.up_rate, p.rate_up), p))
            .child(fact_text("Ratio", format::ratio(h.ratio_permille), p))
            .child(
                fact(
                    "Label",
                    div()
                        .text_color(label_fg)
                        .child(label_text)
                        .into_any_element(),
                    p,
                )
                .id("detail-category")
                .debug_selector(|| "detail-category".into())
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &gpui::MouseDownEvent, window, cx| {
                        this.category_menu(ev.position, window, cx)
                    }),
                ),
            )
            .child(
                copy_fact("Hash", hash.clone(), "copy-hash", p)
                    .on_click(cx.listener(move |this, _, _, cx| this.copy(hash.clone(), cx))),
            )
            .child(
                copy_fact("Location", path.clone(), "copy-path", p)
                    .on_click(cx.listener(move |this, _, _, cx| this.copy(path.clone(), cx))),
            )
            .child(fact_text("Added", format::long_date(c.added), p))
            .child(fact_text(
                "Private",
                if h.has(flag::PRIVATE) { "Yes" } else { "No" }.to_owned(),
                p,
            ));
        if !c.message.is_empty() {
            facts = facts.child(fact(
                "Message",
                div()
                    .text_color(p.danger)
                    .child(c.message.to_string())
                    .into_any_element(),
                p,
            ));
        }

        // v1's other facts, kept under the design's.
        let more: Vec<(&'static str, String)> = vec![
            (
                "Time active",
                if c.started_at > 0 && h.has(flag::STARTED) {
                    format::eta(Some((now - c.started_at).max(0) as u32), false)
                } else {
                    dash()
                },
            ),
            ("Uploaded", format::bytes(h.up_total)),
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
                "Availability",
                avail.map(|a| format!("{a:.2}")).unwrap_or_else(dash),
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
            ("Completed", format::long_date(c.finished_at)),
        ];
        let mut details = div().flex().flex_col().child(section("More", p));
        for (k, v) in more {
            details = details.child(fact_text(k, v, p));
        }

        let peak = series.as_ref().map(|s| s.peak()).unwrap_or(0);
        div()
            .id("general-tab")
            .debug_selector(|| "general-tab".into())
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(16.))
            .py(px(14.))
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(top)
            .child(facts)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(section("Speed", p))
                    .child(speed_chart(
                        series.map(|s| s.samples().collect()).unwrap_or_default(),
                        peak,
                        p,
                    )),
            )
            .child(details)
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

/// A fact: the name on the left, the value on the right (frame 2a).
fn fact(k: &'static str, v: AnyElement, p: &Palette) -> gpui::Div {
    div()
        .flex()
        .justify_between()
        .items_center()
        .gap(px(12.))
        .h(px(23.))
        .child(div().flex_none().text_color(p.text_muted).child(k))
        .child(
            numerals(div())
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(v),
        )
}

fn fact_text(k: &'static str, v: String, p: &Palette) -> gpui::Div {
    fact(k, div().child(v).into_any_element(), p)
}

/// A fact copied on click: a hash or a path, in Plex Mono.
fn copy_fact(
    k: &'static str,
    v: String,
    id: &'static str,
    p: &Palette,
) -> gpui::Stateful<gpui::Div> {
    let hover = p.control_hover;
    div()
        .id(id)
        .debug_selector(move || id.into())
        .flex()
        .items_center()
        .gap(px(8.))
        .h(px(23.))
        .mx(px(-4.))
        .px(px(4.))
        .rounded(px(4.))
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .tooltip(|_, cx| {
            cx.new(|_| crate::ui::TooltipView("Click to copy".into()))
                .into()
        })
        .child(div().flex_none().text_color(p.text_muted).child(k))
        .child(div().flex_1())
        .child(
            mono(div())
                .min_w_0()
                .text_size(px(11.))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(v),
        )
        .child(icon("copy", 11., p.text_muted))
}

/// A small section heading.
fn section(title: &'static str, p: &Palette) -> gpui::Div {
    div()
        .pb(px(4.))
        .text_size(px(11.))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(p.text_muted)
        .child(title)
}

/// The piece map (E24.5): 192 cells in 48 columns by 4 rows, painted on one canvas.
fn piece_map(cells: Option<Vec<Cell>>, have: Hsla, p: &Palette) -> gpui::Stateful<gpui::Div> {
    let missing = p.track;
    let unknown = cells.is_none();
    div()
        .id("piece-map")
        .debug_selector(|| "piece-map".into())
        .h(px(26.))
        .child(
            canvas(
                move |_, _, _| cells,
                move |bounds: Bounds<Pixels>, cells, window, _| {
                    let gap = 1.;
                    let w = (f32::from(bounds.size.width) - gap * (COLUMNS - 1) as f32)
                        / COLUMNS as f32;
                    let h = (f32::from(bounds.size.height) - gap * (ROWS - 1) as f32) / ROWS as f32;
                    for k in 0..CELLS {
                        // Partial cells fade in with the share of their chunks present.
                        let color = match cells.as_ref().map(|c| c[k]) {
                            Some(Cell::Have) => have,
                            Some(Cell::Partial(pct)) => Hsla {
                                a: 0.25 + 0.6 * pct as f32 / 100.,
                                ..have
                            },
                            _ => missing,
                        };
                        let (col, row) = (k % COLUMNS, k / COLUMNS);
                        let origin = point(
                            bounds.origin.x + px(col as f32 * (w + gap)),
                            bounds.origin.y + px(row as f32 * (h + gap)),
                        );
                        window.paint_quad(fill(Bounds::new(origin, size(px(w), px(h))), color));
                    }
                },
            )
            .size_full(),
        )
        .when(unknown, |d| d.opacity(0.5))
}

/// 5-minute down/up lines with an area under down, gridlines, legend and peak (E7.2).
fn speed_chart(samples: Vec<(u32, u32)>, peak: u32, p: &Palette) -> gpui::Div {
    let (down, up, grid, muted) = (p.accent_bright, p.rate_up, p.divider, p.text_muted);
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
        .w_full()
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
                .h(px(90.))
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
