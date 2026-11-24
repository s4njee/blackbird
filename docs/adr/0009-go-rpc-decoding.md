# ADR-0009: Stream typed Go RPC rows

- Status: accepted (W-S4)
- Date: 2026-11-24

## Context

W-S4 compares XML token streaming with a specialized tokenizer, and JSON tree decoding with a streaming decoder. The targets are 50 ms for XML and 15 ms for JSON on 10,000 rows by 25 fields.

## Decision

Use a streaming, schema-aware path for large calls. For XML-RPC, E13.3 will implement a constrained row reader with explicit error handling and a standards-compatible scalar decoder or fallback for broader XML syntax. For JSON-RPC, use Go's `encoding/json/jsontext` token stream to read result rows into typed fields. Keep fault and normal scalar response handling separate.

Go 1.27.4 on a Linux AMD Ryzen 9 7900X decoded a fixture made from the first 25 fields of the 50 recorded rTorrent rows, repeated 200 times. The timed path checks the same reduction of all 250,000 numbers and strings for each implementation. Values are medians of three runs.

| Decoder | ms per 10k rows | Allocated bytes per run | Allocations per run |
|---|---:|---:|---:|
| `encoding/xml` token loop | 128.79 | 112,289,226 | 3,418,656 |
| Specialized XML row scanner | 3.64 | 0 | 0 |
| `encoding/json` generic tree | 24.97 | 16,424,883 | 574,623 |
| `encoding/json/jsontext` streaming tokens | 4.35 | 981,513 | 19,020 |

## Consequences

- The candidates meet the spike targets on the measured workstation. The specialized XML proof only handles the observed row encoding and scalar escapes. E13.3 still needs a complete production codec, fuzz tests and measurements that include typed row construction.
- Reproduce from `docs/spikes/web` with `go test -run '^$' -bench BenchmarkRPCDecode -benchtime=700ms -count=3`. The runner builds its fixtures from the recorded XML and JSON responses before timing.

[Benchmark source](../spikes/web/rpc_decode_test.go) · [Shared recordings](../../crates/rtorrent-rpc/tests/fixtures/)
