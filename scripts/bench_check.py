#!/usr/bin/env python3
"""Compare criterion results with the stored baseline (plan E11.1).

    cargo bench -p blackbird-core -p blackbird-app -- --warm-up-time 1 --measurement-time 3
    scripts/bench_check.py            # fail on any benchmark > 15% slower than benches/baseline.json
    scripts/bench_check.py --update   # record the current results as the new baseline
    scripts/bench_check.py --against NAME   # compare with criterion's saved baseline NAME
                                            # (cargo bench … -- --save-baseline NAME)
    --current NAMES       compare against these current baselines instead of "new"
                                            # (comma-separated; best time of each wins)
    --only A,B          compare only these benchmarks
    --regressed FILE    write the names of slow benchmarks to FILE, one per line

Timings are medians in nanoseconds. A comparison only means something on one machine:
benches/baseline.json is for checking on a developer's machine. GitHub's shared runners vary
by up to 2x from run to run, so CI benchmarks the previous commit and this one in the same
job and uses --against (see .github/workflows/ci.yml).
"""
import json
import pathlib
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
CRITERION = ROOT / "target" / "criterion"
BASELINE = ROOT / "benches" / "baseline.json"
THRESHOLD = 0.15


def current(names="new"):
    """Median times for one or more comma-separated baselines, taking the best of each."""
    if isinstance(names, str):
        names = names.split(",")
    out = {}
    for name in names:
        for est in CRITERION.glob(f"**/{name}/estimates.json"):
            # Criterion sanitizes a benchmark's directory name but keeps its display id in
            # benchmark.json; use the id so --only/--exact match what Criterion filters on.
            bench = est.parent.parent.relative_to(CRITERION).as_posix()
            info = est.parent / "benchmark.json"
            if info.is_file():
                try:
                    bench = json.loads(info.read_text()).get("full_id") or bench
                except (OSError, ValueError):
                    pass
            value = json.loads(est.read_text())["median"]["point_estimate"]
            if bench not in out or value < out[bench]:
                out[bench] = value
    return out


def main():
    current_names = sys.argv[sys.argv.index("--current") + 1] if "--current" in sys.argv else "new"
    now = current(current_names)
    if not now:
        sys.exit("no criterion results under target/criterion; run cargo bench first")
    if "--update" in sys.argv:
        BASELINE.write_text(json.dumps(dict(sorted(now.items())), indent=2) + "\n")
        print(f"wrote {len(now)} benchmarks to {BASELINE.relative_to(ROOT)}")
        return
    if "--against" in sys.argv:
        name = sys.argv[sys.argv.index("--against") + 1]
        base = current(name)
        if not base:
            sys.exit(f"no criterion baseline named {name!r} under target/criterion")
        print(f"comparing with the {name!r} run on this machine")
    else:
        base = json.loads(BASELINE.read_text())
    only = set(sys.argv[sys.argv.index("--only") + 1].split(",")) if "--only" in sys.argv else None
    worse = []
    for name, ns in sorted(now.items()):
        if only is not None and name not in only:
            continue
        if name not in base:
            print(f"  new   {name}: {ns / 1e6:.3f} ms")
            continue
        change = ns / base[name] - 1
        mark = "SLOW " if change > THRESHOLD else "ok   "
        print(f"  {mark} {name}: {ns / 1e6:.3f} ms ({change:+.1%})")
        if change > THRESHOLD:
            worse.append(name)
    if "--regressed" in sys.argv:
        pathlib.Path(sys.argv[sys.argv.index("--regressed") + 1]).write_text("".join(f"{n}\n" for n in worse))
    if worse:
        sys.exit(f"{len(worse)} benchmark(s) regressed by more than {THRESHOLD:.0%}: {', '.join(worse)}")


if __name__ == "__main__":
    main()
