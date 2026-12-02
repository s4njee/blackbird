#!/usr/bin/env python3
"""Compare criterion results with the stored baseline (plan E11.1).

    cargo bench -p blackbird-core -p blackbird-app -- --warm-up-time 1 --measurement-time 3
    scripts/bench_check.py            # fail on any benchmark > 15% slower than benches/baseline.json
    scripts/bench_check.py --update   # record the current results as the new baseline

Timings are medians in nanoseconds. Record the baseline on the same kind of machine that
checks it (the CI runner class), or the comparison means nothing: CI's bench job uploads its
results as the `criterion` artifact; unpack it into target/criterion and run --update. The
current baseline is from GitHub's ubuntu-24.04 runner (2026-12-02); a desktop measures up to
30% faster on some benchmarks.
"""
import json
import pathlib
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
CRITERION = ROOT / "target" / "criterion"
BASELINE = ROOT / "benches" / "baseline.json"
THRESHOLD = 0.15


def current():
    out = {}
    for est in CRITERION.glob("**/new/estimates.json"):
        bench = est.parent.parent.relative_to(CRITERION).as_posix()
        out[bench] = json.loads(est.read_text())["median"]["point_estimate"]
    return out


def main():
    now = current()
    if not now:
        sys.exit("no criterion results under target/criterion; run cargo bench first")
    if "--update" in sys.argv:
        BASELINE.write_text(json.dumps(dict(sorted(now.items())), indent=2) + "\n")
        print(f"wrote {len(now)} benchmarks to {BASELINE.relative_to(ROOT)}")
        return
    base = json.loads(BASELINE.read_text())
    worse = []
    for name, ns in sorted(now.items()):
        if name not in base:
            print(f"  new   {name}: {ns / 1e6:.3f} ms")
            continue
        change = ns / base[name] - 1
        mark = "SLOW " if change > THRESHOLD else "ok   "
        print(f"  {mark} {name}: {ns / 1e6:.3f} ms ({change:+.1%})")
        if change > THRESHOLD:
            worse.append(name)
    if worse:
        sys.exit(f"{len(worse)} benchmark(s) regressed by more than {THRESHOLD:.0%}: {', '.join(worse)}")


if __name__ == "__main__":
    main()
