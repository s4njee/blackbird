//! S4 spike: a 13-column `uniform_list` table with 10,000 live rows (plan E0.5).
//!
//! It auto-scrolls continuously while 10% of rows change every second, records frame
//! intervals and per-frame row-building time for `--frames` frames, prints percentiles and
//! exits. Run with `cargo run --release -p rstorrent-app --example table_spike`.
//! Flags: `--rows N`, `--frames N`, `--static` (no data updates), `--scroll ROWS_PER_FRAME`.

use std::ops::Range;
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{
    App, Bounds, Context, Hsla, SharedString, UniformListScrollHandle, Window, WindowBounds,
    WindowOptions, div, point, px, relative, rgb, size, uniform_list,
};

const ROW_H: f32 = 26.0;
/// Column widths from the design; 0 marks the flexible Name column.
const COLS: [f32; 13] = [
    32., 0., 72., 128., 100., 80., 72., 84., 84., 64., 52., 120., 104.,
];

struct Row {
    queue: SharedString,
    name: SharedString,
    size: SharedString,
    progress: f32,
    pct: SharedString,
    status: SharedString,
    seeds: SharedString,
    peers: SharedString,
    down: SharedString,
    up: SharedString,
    eta: SharedString,
    ratio: SharedString,
    tracker: SharedString,
    added: SharedString,
}

fn fmt_rate(bps: u64) -> SharedString {
    if bps == 0 {
        "—".into()
    } else if bps >= 1 << 20 {
        format!("{:.1} MiB/s", bps as f64 / (1u64 << 20) as f64).into()
    } else {
        format!("{} KiB/s", bps >> 10).into()
    }
}

impl Row {
    fn random(i: usize, rng: &mut fastrand::Rng) -> Self {
        let mut r = Row {
            queue: (i + 1).to_string().into(),
            name: format!("synthetic-torrent-{i:05}-{}.iso", rng.alphanumeric()).into(),
            size: format!("{:.2} GiB", rng.f32() * 100.0).into(),
            progress: 0.0,
            pct: SharedString::default(),
            status: SharedString::default(),
            seeds: format!("{} ({})", rng.u32(..50), rng.u32(..2000)).into(),
            peers: format!("{} ({})", rng.u32(..20), rng.u32(..500)).into(),
            down: SharedString::default(),
            up: SharedString::default(),
            eta: SharedString::default(),
            ratio: format!("{:.2}", rng.f32() * 4.0).into(),
            tracker: [
                "academictorrents.com",
                "bt1.archive.org",
                "torrent.ubuntu.com",
            ][i % 3]
                .into(),
            added: format!(
                "10-{:02} {:02}:{:02}",
                rng.u8(1..31),
                rng.u8(..24),
                rng.u8(..60)
            )
            .into(),
        };
        r.update(rng);
        r
    }

    /// Recompute the live fields; display strings are cached until the next change.
    fn update(&mut self, rng: &mut fastrand::Rng) {
        self.progress = rng.f32();
        self.pct = format!("{:.1}%", self.progress * 100.0).into();
        let downloading = self.progress < 1.0 && rng.bool();
        self.status = if downloading {
            "Downloading"
        } else {
            "Seeding"
        }
        .into();
        self.down = fmt_rate(if downloading { rng.u64(..50 << 20) } else { 0 });
        self.up = fmt_rate(rng.u64(..4 << 20));
        self.eta = if downloading {
            format!("{}m {}s", rng.u8(..60), rng.u8(..60)).into()
        } else {
            "∞".into()
        };
    }
}

struct Stats {
    frames: usize,
    last_frame: Option<Instant>,
    intervals: Vec<Duration>,
    build: Vec<Duration>,
    build_this_frame: Duration,
}

struct Table {
    rows: Vec<Row>,
    scroll: UniformListScrollHandle,
    offset: f32,
    rng: fastrand::Rng,
    stats: Stats,
    target_frames: usize,
    scroll_rows: f32,
}

impl Table {
    fn new(
        n: usize,
        target_frames: usize,
        live: bool,
        scroll_rows: f32,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut rng = fastrand::Rng::with_seed(4);
        let rows = (0..n).map(|i| Row::random(i, &mut rng)).collect();
        // 10% of rows change every second, like a busy 1 Hz poll.
        if live {
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    let ok = this.update(cx, |t, cx| {
                        let n = t.rows.len();
                        for _ in 0..n / 10 {
                            let i = t.rng.usize(..n);
                            let mut rng = fastrand::Rng::with_seed(t.rng.u64(..));
                            t.rows[i].update(&mut rng);
                        }
                        cx.notify();
                    });
                    if ok.is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
        Table {
            rows,
            scroll: UniformListScrollHandle::new(),
            offset: 0.0,
            rng,
            stats: Stats {
                frames: 0,
                last_frame: None,
                intervals: vec![],
                build: vec![],
                build_this_frame: Duration::ZERO,
            },
            target_frames,
            scroll_rows,
        }
    }

    fn render_rows(
        &mut self,
        range: Range<usize>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Vec<gpui::Div> {
        let start = Instant::now();
        let text: Hsla = rgb(0xfafafa).into();
        let muted: Hsla = rgb(0xa9aed6).into();
        let out = range
            .map(|i| {
                let r = &self.rows[i];
                let bg = if i % 2 == 1 {
                    rgb(0x1b2e50)
                } else {
                    rgb(0x182a4b)
                };
                let cell = |w: f32| {
                    let c = div().px(px(8.)).overflow_hidden().whitespace_nowrap();
                    if w == 0.0 {
                        c.flex_1().min_w(px(220.))
                    } else {
                        c.w(px(w)).flex_none()
                    }
                };
                div()
                    .flex()
                    .items_center()
                    .h(px(ROW_H))
                    .bg(bg)
                    .text_color(text)
                    .child(cell(COLS[0]).text_color(muted).child(r.queue.clone()))
                    .child(cell(COLS[1]).child(r.name.clone()))
                    .child(cell(COLS[2]).child(r.size.clone()))
                    .child(
                        cell(COLS[3])
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                div()
                                    .flex_1()
                                    .h(px(4.))
                                    .rounded_full()
                                    .bg(rgb(0x29436e))
                                    .child(
                                        div()
                                            .h_full()
                                            .w(relative(r.progress))
                                            .rounded_full()
                                            .bg(rgb(0x7fa8ff)),
                                    ),
                            )
                            .child(div().w(px(40.)).text_color(muted).child(r.pct.clone())),
                    )
                    .child(cell(COLS[4]).child(r.status.clone()))
                    .child(cell(COLS[5]).child(r.seeds.clone()))
                    .child(cell(COLS[6]).child(r.peers.clone()))
                    .child(cell(COLS[7]).child(r.down.clone()))
                    .child(cell(COLS[8]).child(r.up.clone()))
                    .child(cell(COLS[9]).child(r.eta.clone()))
                    .child(cell(COLS[10]).child(r.ratio.clone()))
                    .child(cell(COLS[11]).text_color(muted).child(r.tracker.clone()))
                    .child(cell(COLS[12]).text_color(muted).child(r.added.clone()))
            })
            .collect();
        self.stats.build_this_frame += start.elapsed();
        out
    }

    fn report(&self) {
        let pct = |v: &[Duration], p: f64| {
            let mut v = v.to_vec();
            v.sort();
            v[((v.len() - 1) as f64 * p) as usize].as_secs_f64() * 1e3
        };
        let s = &self.stats;
        println!(
            "rows: {}, frames measured: {}",
            self.rows.len(),
            s.intervals.len()
        );
        for (name, v) in [("frame interval", &s.intervals), ("row build", &s.build)] {
            println!(
                "{name:>15}: p50 {:.2} ms  p95 {:.2} ms  p99 {:.2} ms  max {:.2} ms",
                pct(v, 0.50),
                pct(v, 0.95),
                pct(v, 0.99),
                pct(v, 1.0)
            );
        }
    }
}

impl Render for Table {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        // Skip warm-up frames (font loading, first layout).
        if let Some(last) = self.stats.last_frame
            && self.stats.frames > 30
        {
            self.stats.intervals.push(now - last);
            self.stats.build.push(self.stats.build_this_frame);
        }
        self.stats.last_frame = Some(now);
        self.stats.build_this_frame = Duration::ZERO;
        self.stats.frames += 1;
        if self.stats.intervals.len() >= self.target_frames {
            self.report();
            cx.quit();
        }

        // Scroll a few rows per frame and wrap at the end.
        let max = (self.rows.len() as f32 - 40.0) * ROW_H;
        self.offset = (self.offset + self.scroll_rows * ROW_H) % max;
        self.scroll
            .0
            .borrow()
            .base_handle
            .set_offset(point(px(0.), px(-self.offset)));
        window.request_animation_frame();

        div()
            .size_full()
            .bg(rgb(0x182a4b))
            .text_size(px(12.))
            .child(
                uniform_list("torrents", self.rows.len(), cx.processor(Self::render_rows))
                    .size_full()
                    .track_scroll(&self.scroll),
            )
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mut rows = 10_000;
    let mut frames = 600;
    let mut live = true;
    let mut scroll_rows = 3.0;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--rows" => rows = args.next().and_then(|v| v.parse().ok()).unwrap_or(rows),
            "--frames" => frames = args.next().and_then(|v| v.parse().ok()).unwrap_or(frames),
            "--static" => live = false,
            "--scroll" => {
                scroll_rows = args
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(scroll_rows)
            }
            _ => {}
        }
    }
    gpui_platform::application().run(move |cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1440.), px(900.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            |_, cx| cx.new(|cx| Table::new(rows, frames, live, scroll_rows, cx)),
        )
        .expect("open window");
        cx.activate(true);
    });
}
