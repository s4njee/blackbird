//! Scale benchmarks (plan E11.1): decoding a slim multicall and applying it to the store,
//! at 1k, 10k and 50k torrents. `scripts/bench_check.py` compares them with the baseline.

use std::time::Instant;

use blackbird_core::Store;
use blackbird_core::rows::SlimRow;
use blackbird_core::store::Scope;
use criterion::{BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use rtorrent_rpc::cmd::RowsInto;
use rtorrent_rpc::{Protocol, Value, rows, xmlrpc};

const SIZES: [usize; 3] = [1_000, 10_000, 50_000];

fn slim_value(n: usize, tick: u64) -> Value {
    Value::Array(
        (0..n)
            .map(|i| {
                Value::Array(vec![
                    Value::from(format!("{i:040X}")),
                    Value::Int(1),
                    Value::Int(1),
                    Value::Int((i % 3 != 0) as i64),
                    Value::Int((i % 4 == 0) as i64),
                    Value::Int(0),
                    Value::Int(((i as u64 * 37 + tick) % 100_000) as i64),
                    Value::Int(((i as u64 * 11 + tick) % 50_000) as i64),
                    Value::Int((i as i64) * 16_384),
                    Value::from(""),
                    Value::Int((i % 50) as i64),
                    Value::Int((i % 7) as i64),
                    Value::Int((i as i64) * 1_000),
                    Value::from(""),
                    Value::from(""),
                    Value::from(""),
                ])
            })
            .collect(),
    )
}

fn slim_rows(n: usize, tick: u64) -> Vec<SlimRow> {
    let body = xmlrpc::encode_response(&slim_value(n, tick)).unwrap();
    decode(Protocol::Xml, body.as_bytes())
}

fn decode(protocol: Protocol, body: &[u8]) -> Vec<SlimRow> {
    let mut out = Vec::new();
    rows::decode(
        protocol,
        body,
        &mut RowsInto::<SlimRow, _>::new(|r| {
            out.push(r);
            Ok(())
        }),
    )
    .unwrap();
    out
}

fn bench_decode(c: &mut Criterion) {
    let mut g = c.benchmark_group("decode_slim");
    for n in SIZES {
        let xml = xmlrpc::encode_response(&slim_value(n, 0))
            .unwrap()
            .into_bytes();
        let json = format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":0,\"result\":{}}}",
            rtorrent_rpc::jsonrpc::to_json(&slim_value(n, 0)).unwrap()
        )
        .into_bytes();
        g.throughput(Throughput::Elements(n as u64));
        g.bench_with_input(BenchmarkId::new("xml", n), &xml, |b, body| {
            b.iter(|| decode(Protocol::Xml, body))
        });
        g.bench_with_input(BenchmarkId::new("json", n), &json, |b, body| {
            b.iter(|| decode(Protocol::Json, body))
        });
    }
    g.finish();
}

fn bench_store(c: &mut Criterion) {
    let mut g = c.benchmark_group("store_apply");
    for n in SIZES {
        let mut store = Store::default();
        store.apply_slim(slim_rows(n, 0), Scope::All, Instant::now());
        // Two alternating polls, so every apply changes rates.
        let polls = [slim_rows(n, 1), slim_rows(n, 2)];
        let mut k = 0;
        g.throughput(Throughput::Elements(n as u64));
        g.bench_function(BenchmarkId::from_parameter(n), |b| {
            b.iter_batched(
                || {
                    k += 1;
                    polls[k % 2].clone()
                },
                |rows| store.apply_slim(rows, Scope::All, Instant::now()),
                criterion::BatchSize::LargeInput,
            )
        });
    }
    g.finish();
}

criterion_group! {
    name = benches;
    config = Criterion::default().sample_size(20);
    targets = bench_decode, bench_store
}
criterion_main!(benches);
