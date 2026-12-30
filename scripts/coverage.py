#!/usr/bin/env python3
"""The coverage ratchet: fail when tests cover less of the code than the floor, and raise the floor when they cover more.

  cargo llvm-cov --json --summary-only --ignore-filename-regex vendor --output-path coverage.json
  python scripts/coverage.py coverage.json

The floor is kept in results/coverage.json, which CI commits when it moves. It only ever goes up.
"""
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
KEPT = ROOT / "results" / "coverage.json"
START = 2
# Tests that wait for timers do not reach quite the same lines every time.
SLACK = 0.3


def main():
    data = json.loads(Path(sys.argv[1]).read_text(encoding="utf-8"))["data"][0]
    lines = data["totals"]["lines"]["percent"]
    floor = json.loads(KEPT.read_text(encoding="utf-8"))["floor"] if KEPT.is_file() else START
    print(f"Lines covered by tests: {lines:.1f}% (floor {floor}%)\n")
    print("| File | Lines covered | Not covered |\n|---|---:|---:|")
    for f in sorted(data["files"], key=lambda f: f["summary"]["lines"]["covered"] - f["summary"]["lines"]["count"]):
        s = f["summary"]["lines"]
        name = f["filename"].replace("\\", "/").rsplit("/src/", 1)[-1]
        print(f"| {name} | {s['percent']:.0f}% | {s['count'] - s['covered']} |")
    if lines < floor:
        sys.exit(f"\nCoverage fell below the floor: {lines:.1f}% is less than {floor}%. Add tests for what is new.")
    raised = max(floor, int(lines - SLACK))
    KEPT.write_text(json.dumps({"lines": round(lines, 1), "floor": raised}) + "\n", encoding="utf-8", newline="\n")
    if raised > floor:
        print(f"\nThe floor goes up from {floor}% to {raised}%.")


if __name__ == "__main__":
    main()
