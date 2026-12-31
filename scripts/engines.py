#!/usr/bin/env python3
"""Write the table of JavaScript engines into the README, from results/zoo.json."""
import json
from html import escape
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
START, END = "<!-- engines:start -->", "<!-- engines:end -->"
TOP = 10


def share(v):
    return "–" if v is None else f"{v * 100:.0f}%"


def section(data):
    ours = data["brio"]
    rows = [dict(e, ours=False) for e in data["engines"]]
    rows.append({"name": "Brio", "url": "brio", "language": "Rust", "jit": False, "ours": True, **{k: ours[k] for k in ("score", "es5", "es6", "later")}})
    rows.sort(key=lambda e: -e["score"])
    place = next(i for i, e in enumerate(rows, 1) if e["ours"])
    best = rows[0]["score"]
    ref = data["reference"]
    out = [
        "## Brio among the JavaScript engines",
        "",
        f"**Brio is at place {place} with a score of {ours['score']:,}**, among the engines of the [JavaScript engines zoo](https://zoo.js.org/), "
        f"by the zoo's [own tests](https://github.com/ivankra/javascript-zoo). These are the first {TOP}" + (" and Brio" if place > TOP else "") + f" of {len(rows)}.",
        "",
        "| Place | Engine | Written in | JIT | Score | ES1–ES5 | ES6 | ES2016+ |",
        "|---:|---|---|:---:|---:|---:|---:|---:|",
    ]
    shown = list(enumerate(rows, 1))[:TOP]
    if place > TOP:
        shown = shown[: TOP - 1] + [(place, rows[place - 1])]
    for i, e in shown:
        name = escape(e["name"]).replace("|", "\\|")
        star = "" if e.get("all", True) else " ¹"
        if e["ours"]:
            cells = [f"**{i}**", '<img src="docs/logos/brio.png" width="18" alt=""> **Brio**', "**Rust**", ""]
            cells += [f"**{x}**" for x in (f"{e['score']:,}", share(e["es5"]), share(e["es6"]), share(e["later"]))]
        else:
            cells = [str(i), (f"[{name}]({e['url']})" if e["url"] else name) + star, e["language"], "✓" if e["jit"] else "", f"{e['score']:,}", share(e["es5"]), share(e["es6"]), share(e["later"])]
        out.append("| " + " | ".join(cells) + " |")
    out += [
        "",
        f"The score is that of the V8 benchmark suite, version 7; higher is better, and the fastest engine has {best:,}. Those of the others are the zoo's, from its own machine. "
        f"Brio's is measured by CI and put on the same scale with {ref['name']}, which runs next to it: Brio got {ours['raw_score']:,} there and {ref['name']} {ref['raw_score']:,}, which has {ref['zoo_score']:,} in the zoo. "
        "Engines with a tick under JIT compile scripts to machine code; the others interpret them. The last columns are the shares of the zoo's conformance tests passed.",
        "",
    ]
    if not all(e.get("all", True) for _, e in shown):
        out += ["¹ Does not get through all eight benchmarks; the score is the mean of those it can do.", ""]
    return "\n".join(out)


def main():
    f = ROOT / "results" / "zoo.json"
    if not f.is_file():
        return
    readme = ROOT / "README.md"
    text = readme.read_text(encoding="utf-8")
    a, b = text.index(START), text.index(END)
    text = text[: a + len(START)] + "\n\n" + section(json.loads(f.read_text(encoding="utf-8"))) + "\n" + text[b:]
    readme.write_text(text, encoding="utf-8", newline="\n")


if __name__ == "__main__":
    main()
