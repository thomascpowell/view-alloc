#!/usr/bin/env python3

# race.py
#  runs demos/workload with and without view_alloc (via runner.sh)
#  writes per-trial runtimes to data/race.csv

import csv
import os
import re
import subprocess
import sys
from pathlib import Path

TRIALS = 10
EPOCH = 50

DIR = Path(__file__).resolve().parent
RUNNER = DIR / "runner.sh"
WORKLOAD = DIR / "../../demos/bin/workload"
OUT = DIR / "data/race.csv"

ELAPSED = re.compile(r"elapsed ([\d.]+)s")
SUMMARY = re.compile(
    r"epochs (\d+) \| average hot pages/epoch ([\d.]+) \| allocations (\d+) \| pages (\d+)"
)


def parse_elapsed(output: str, label: str) -> float:
    match = ELAPSED.search(output)
    if not match:
        sys.exit(f"error: no elapsed time for {label}\n{output}")
    return float(match.group(1))


def run_baseline() -> float:
    res = subprocess.run([WORKLOAD], capture_output=True, text=True)
    if res.returncode != 0:
        sys.exit(f"error: baseline run failed\n{res.stderr}")
    return parse_elapsed(res.stdout, "baseline")


def run_profiled() -> tuple[float, int, int]:
    args = [
        RUNNER,
        "--skip-tui",
        "--logging=false",
        f"--epoch={EPOCH}",
        "--",
        WORKLOAD,
    ]
    res = subprocess.run(args, capture_output=True, text=True)
    if res.returncode != 0:
        sys.exit(f"error: profiled run failed\n{res.stderr}")

    match = SUMMARY.search(res.stdout)
    if not match:
        sys.exit(f"error: no profiler summary\n{res.stdout}")
    epochs, allocs = int(match.group(1)), int(match.group(3))
    if epochs == 0 or allocs == 0:
        sys.exit(
            f"error: profiler captured too little data (epochs={epochs}, allocs={allocs})"
        )

    return parse_elapsed(res.stderr, "profiled"), epochs, allocs


def main() -> None:
    if os.geteuid() != 0:
        sys.exit("error: run with sudo")
    if not WORKLOAD.is_file():
        sys.exit(f"error: {WORKLOAD} not found (run `make -C demos`)")

    baseline: list[float] = []
    profiled: list[float] = []
    epochs_seen: list[int] = []
    allocs_seen: list[int] = []

    for trial in range(TRIALS):
        order = ("baseline", "profiled") if trial % 2 == 0 else ("profiled", "baseline")
        prefix = f"trial {trial + 1}/{TRIALS}: "
        for i, mode in enumerate(order):
            lead = prefix if i == 0 else " " * len(prefix)
            print(f"{lead}running {mode}...", file=sys.stderr)
            if mode == "baseline":
                baseline.append(run_baseline())
            else:
                elapsed, epochs, allocs = run_profiled()
                profiled.append(elapsed)
                epochs_seen.append(epochs)
                allocs_seen.append(allocs)

    OUT.parent.mkdir(parents=True, exist_ok=True)
    with OUT.open("w", newline="") as f:
        w = csv.writer(f)
        w.writerow(["trial", "baseline", "profiled", "epochs", "allocs"])
        for i, (b, p, e, a) in enumerate(
            zip(baseline, profiled, epochs_seen, allocs_seen), 1
        ):
            w.writerow([i, f"{b:.4f}", f"{p:.4f}", e, a])


if __name__ == "__main__":
    main()
