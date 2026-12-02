#!/usr/bin/env python3

# locality.py
#  profiles demos/good_locality and demos/bad_locality with runner.sh
#  writes per-trial average hot pages/epoch to data/locality.csv

import csv
import os
import re
import subprocess
import sys
from pathlib import Path

TRIALS = 10
DURATION = 10
EPOCH = 50

DIR = Path(__file__).resolve().parent
RUNNER = DIR / "runner.sh"
BIN = DIR / "../../demos/bin"
OUT = DIR / "data/locality.csv"
PROGRAMS = ("good_locality", "bad_locality")
SUMMARY = re.compile(r"epochs (\d+) \| average hot pages/epoch ([\d.]+) \|")


def profile(name: str) -> float:
    args = [
        RUNNER,
        "--skip-tui",
        "--logging=false",
        f"--duration={DURATION}",
        f"--epoch={EPOCH}",
        "--",
        BIN / name,
    ]
    res = subprocess.run(args, capture_output=True, text=True)
    if res.returncode != 0:
        sys.exit(f"error: profiling {name} failed\n{res.stderr}")
    match = SUMMARY.search(res.stdout)
    if not match:
        sys.exit(f"error: no summary for {name}\n{res.stdout}")
    return float(match.group(2))


def main() -> None:
    if os.geteuid() != 0:
        sys.exit("error: run with sudo")
    for name in PROGRAMS:
        if not (BIN / name).is_file():
            sys.exit(f"error: {BIN / name} not found")

    hot: dict[str, list[float]] = {name: [] for name in PROGRAMS}
    for trial in range(TRIALS):
        order = PROGRAMS if trial % 2 == 0 else PROGRAMS[::-1]
        prefix = f"trial {trial + 1}/{TRIALS}: "
        for i, name in enumerate(order):
            lead = prefix if i == 0 else " " * len(prefix)
            print(f"{lead}profiling {name} for {DURATION}s...", file=sys.stderr)
            hot[name].append(profile(name))

    OUT.parent.mkdir(parents=True, exist_ok=True)
    with OUT.open("w", newline="") as f:
        w = csv.writer(f)
        w.writerow(["trial", "good", "bad"])
        for i, (g, b) in enumerate(zip(hot["good_locality"], hot["bad_locality"]), 1):
            w.writerow([i, f"{g:.1f}", f"{b:.1f}"])


if __name__ == "__main__":
    main()
