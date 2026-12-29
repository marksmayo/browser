#!/usr/bin/env python3
"""Render features.json as a medal table (FEATURES.md).

Gold = has the feature, silver = partly, blank = not at all. Events in which
every browser takes gold are left out: they do not separate the field.
"""
import json
import os
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
BROWSERS = [("ours", "browser (ours)"), ("chrome", "Chrome"), ("firefox", "Firefox"), ("edge", "Edge")]
MEDAL = {"gold": "\U0001F947", "silver": "\U0001F948", "none": ""}


def main():
    events = json.loads((HERE / "features.json").read_text(encoding="utf-8"))["events"]
    for e in events:
        for key, _ in BROWSERS:
            if e[key] not in MEDAL:
                sys.exit(f"bad medal {e[key]!r} for {key} in {e['event']!r}")
    contested = [e for e in events if any(e[k] != "gold" for k, _ in BROWSERS)]
    dropped = len(events) - len(contested)

    out = ["# Feature medal table", ""]
    out.append("\U0001F947 has the feature, \U0001F948 has it partly, blank means not at all.")
    out.append(f"{dropped} events where all four browsers take gold are left out, because they do not separate the field.")
    out += ["", "## Medal count", "", "| Browser | \U0001F947 Gold | \U0001F948 Silver | No medal |", "|---|---:|---:|---:|"]
    for key, name in BROWSERS:
        g = sum(e[key] == "gold" for e in contested)
        s = sum(e[key] == "silver" for e in contested)
        out.append(f"| {name} | {g} | {s} | {len(contested) - g - s} |")
    category = None
    for e in contested:
        if e["category"] != category:
            category = e["category"]
            out += ["", f"## {category}", "", "| Event | " + " | ".join(n for _, n in BROWSERS) + " | Notes |", "|---|" + ":---:|" * len(BROWSERS) + "---|"]
        out.append(f"| {e['event']} | " + " | ".join(MEDAL[e[k]] for k, _ in BROWSERS) + f" | {e.get('note', '')} |")
    out += [
        "",
        "Our column is updated by hand as features land and should match what the code does today. "
        "The Chrome, Firefox and Edge columns are curated and may lag their latest releases. "
        "Generated from `features/features.json` by `features/medals.py`.",
        "",
    ]
    md = "\n".join(out)
    (HERE.parent / "FEATURES.md").write_text(md, encoding="utf-8")
    if os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as f:
            f.write(md + "\n")
    print(f"wrote FEATURES.md: {len(contested)} contested events, {dropped} dropped")


if __name__ == "__main__":
    main()
