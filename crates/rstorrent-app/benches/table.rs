//! Table benchmarks (plan E11.1, NFR-3/NFR-4): rebuilding, sorting, filtering and searching
//! the torrent table model at 1k, 10k and 50k torrents.

use std::time::Instant;

use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use rstorrent_app::state::SortState;
use rstorrent_app::table::columns::ColumnId;
use rstorrent_app::table::filter::{Filter, StatusFilter};
use rstorrent_app::table::model::TableModel;
use rstorrent_core::Store;
use rstorrent_core::rows::{SlimRow, StaticRow};
use rstorrent_core::store::Scope;

const SIZES: [usize; 3] = [1_000, 10_000, 50_000];
const WORDS: [&str; 8] = [
    "ubuntu", "debian", "fedora", "archive", "dataset", "season", "remux", "flac",
];

fn store(n: usize) -> Store {
    let mut s = Store::default();
    let now = Instant::now();
    let hash = |i: usize| format!("{i:040X}");
    s.apply_slim(
        (0..n)
            .map(|i| SlimRow {
                hash: hash(i),
                state: 1,
                open: true,
                active: i % 3 != 0,
                complete: i % 4 == 0,
                down_rate: (i as u64 * 37) % 100_000,
                up_rate: (i as u64 * 11) % 50_000,
                completed_bytes: i as u64 * 1000,
                ..Default::default()
            })
            .collect(),
        Scope::All,
        now,
    );
    s.apply_static(
        (0..n)
            .map(|i| StaticRow {
                hash: hash(i),
                name: format!("{} {} {i}", WORDS[i % 8], WORDS[(i / 8) % 8]),
                size_bytes: 1_000_000 + i as u64,
                category: ["Linux", "Media", "Data", ""][i % 4].into(),
                tracker_urls: format!("https://tr{}.example.org/announce|", i % 40),
                ..Default::default()
            })
            .collect(),
        now,
    );
    s
}

fn bench(c: &mut Criterion) {
    for n in SIZES {
        let s = store(n);
        let mut m = TableModel::new(SortState::default());
        m.rebuild(&s);
        c.bench_function(&format!("table_rebuild/{n}"), |b| b.iter(|| m.rebuild(&s)));
        c.bench_with_input(BenchmarkId::new("table_sort", n), &n, |b, _| {
            b.iter(|| {
                m.toggle_sort(&s, ColumnId::Down);
                m.toggle_sort(&s, ColumnId::Name);
            })
        });
        c.bench_with_input(BenchmarkId::new("table_filter", n), &n, |b, _| {
            b.iter(|| {
                m.set_filter(
                    &s,
                    Filter {
                        status: Some(StatusFilter::Downloading),
                        category: Some("Media".into()),
                        ..Default::default()
                    },
                );
                m.set_filter(&s, Filter::default());
            })
        });
        c.bench_with_input(BenchmarkId::new("table_search", n), &n, |b, _| {
            b.iter(|| {
                m.set_filter(
                    &s,
                    Filter {
                        query: "deb arc tracker:tr1".into(),
                        ..Default::default()
                    },
                );
                m.set_filter(&s, Filter::default());
            })
        });
    }
}

criterion_group! {
    name = benches;
    config = Criterion::default().sample_size(10);
    targets = bench
}
criterion_main!(benches);
