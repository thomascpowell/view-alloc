#!/usr/bin/env python3

# locality.py
#  profiles demos/good_locality and demos/bad_locality with runner.sh
#  runs many trials and compares hot pages/epoch across them

import re
import statistics
import subprocess
import sys
from pathlib import Path

TRIALS = 10
DURATION = 10
EPOCH = 50

DIR = Path(__file__).resolve().parent
RUNNER = DIR / "runner.sh"
BIN = DIR / "../../demos/bin"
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

    good, bad = hot["good_locality"], hot["bad_locality"]
    diff = [b - g for g, b in zip(good, bad)]

    print(f"\n{'trial':>5} {'good':>8} {'bad':>8} {'diff':>8}")
    for i, (g, b, d) in enumerate(zip(good, bad, diff)):
        print(f"{i + 1:>5} {g:8.1f} {b:8.1f} {d:8.1f}")

    med = statistics.median
    print(f"\nhot pages per epoch, median over {TRIALS} trials")
    print(f"  good_locality  {med(good):7.1f}")
    print(f"  bad_locality   {med(bad):7.1f}")
    print(f"  bad - good     {med(diff):7.1f}")

    ratio = med(bad) / med(good)
    fewer = 100 * (1 - 1 / ratio)
    print(
        f"\ngood_locality touches {fewer:.1f}% fewer hot pages per epoch "
        + f"(bad_locality: {ratio:.1f}x as many, ratio of medians)"
    )


if __name__ == "__main__":
    main()
