#!/usr/bin/env python3
"""Write the badges at the top of README.md: build state, the test scores of each engine (Gliss, which
renders, and Brio, which runs JavaScript), size and lines of code.

Lines of code leave out blank lines, comments and `vendor/` (other people's code). Scores and size
come from results/*.json, so CI keeps them up to date. The section between the badge markers in
README.md is replaced.
"""
import json
import re
import subprocess
import sys
from pathlib import Path
from urllib.parse import quote

import podium

ROOT = Path(__file__).resolve().parent.parent
REPO = "https://github.com/marksmayo/browser"
START, END = "<!-- badges:start -->", "<!-- badges:end -->"
# Extension: name, colour, logo, start of a comment line.
LANGUAGES = {
    ".rs": ("Rust", "dea584", "rust", "//"),
    ".js": ("JavaScript", "f1e05a", "javascript", "//"),
    ".py": ("Python", "3572a5", "python", "#"),
    ".css": ("CSS", "663399", "css", None),
    ".yml": ("YAML", "cb171e", "yaml", "#"),
}


# The suites that measure the JavaScript engine alone; the rest measure the rendering engine, or both together.
SCRIPT = ("jetstream", "octane", "kraken", "ares6", "es262", "esnext")
# Tests that count the milliseconds.
LOWER = ("kraken", "ares6")
SUITES = {
    "css3test": "CSS3 Test", "wpt-dom": "WPT DOM", "wpt-css": "WPT CSS", "wpt-webrtc": "WPT WebRTC", "wpt-csp": "WPT CSP", "wpt-idb": "WPT IndexedDB",
    "browseraudit": "BrowserAudit", "badssl": "badssl.com", "speedometer": "Speedometer 3.1", "jetstream": "JetStream 3",
    "motionmark": "MotionMark 1.3.2", "octane": "Octane 2.0", "kraken": "Kraken 1.1", "ares6": "ARES-6",
    "es262": "ECMA-262", "esnext": "ES.Next",
}


def grade(share):
    return "brightgreen" if share >= 1 else "yellowgreen" if share > 0.7 else "yellow" if share > 0.4 else "orange"


def badge(label, value, colour, link, logo=None):
    part = lambda s: quote(s.replace("-", "--").replace("_", "__"), safe="")
    url = f"https://img.shields.io/badge/{part(label)}-{part(value)}-{colour}" + (f"?logo={logo}&logoColor=white" if logo else "")
    return f"[![{label}: {value}]({url})]({link})"


def lines_of_code():
    files = subprocess.run(["git", "ls-files"], cwd=ROOT, capture_output=True, text=True, check=True).stdout.splitlines()
    count = {}
    for name in files:
        path = ROOT / name
        kind = LANGUAGES.get(path.suffix)
        if not kind or name.startswith("vendor/") or not path.is_file():
            continue
        text = path.read_text(encoding="utf-8")
        if path.suffix in (".js", ".css"):
            text = re.sub(r"^\s*/\*.*?\*/", "", text, flags=re.S | re.M)
        if path.suffix == ".py":
            text = re.sub(r'^\s*""".*?"""', "", text, flags=re.S | re.M)
        code = [s for s in map(str.strip, text.splitlines()) if s and not (kind[3] and s.startswith(kind[3]))]
        count[path.suffix] = count.get(path.suffix, 0) + len(code)
    return count


def load(name):
    try:
        return json.loads((ROOT / "results" / name).read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return {}


def alike(test, row):
    """The browsers whose results in a test can be ranked together: all, but for tests of speed those of one machine."""
    return [b for b in podium.BROWSERS if row.get(b) is not None and not (test in podium.TIMED and b in row["apart"])]


def placed(test, row):
    """Our place in the table of a test."""
    return podium.rank({b: row[b] for b in alike(test, row)}, test not in LOWER)["ours"]


def main():
    conf = podium.load_conformance()
    table = lambda test: "#" + podium.anchor(test)
    state = [
        f"[![CI]({REPO}/actions/workflows/ci.yml/badge.svg)]({REPO}/actions/workflows/ci.yml)",
        "[![CodSpeed](https://img.shields.io/endpoint?url=https://codspeed.io/badge.json)](https://app.codspeed.io/marksmayo/browser?utm_source=badge)",
        badge("license", "MIT", "blue", "LICENSE"),
        badge("platforms", "Windows | macOS | Linux", "555", f"{REPO}/actions/workflows/ci.yml"),
        f"[![Last commit](https://img.shields.io/github/last-commit/marksmayo/browser)]({REPO}/commits/main)",
    ]
    gliss, script = [], []
    for key, name in (("acid1", "Acid1"), ("acid2", "Acid2")):
        score = conf.get(key, {}).get("ours")
        if score is not None:
            # The same line as the podium: what is left are differences in font smoothing.
            ok = score >= 95.0
            gliss.append(badge(name, "pass" if ok else "fail", "brightgreen" if ok else "red", table(key)))
    for key, name, most in (("acid3", "Acid3", 100), ("html5test", "HTML5test", 555)):
        score = conf.get(key, {}).get("ours")
        if score is not None:
            gliss.append(badge(name, f"#{placed(key, conf[key])}, {score}/{most}", grade(score / most), table(key)))
    # The rest have no full mark, so the colour says how close it is to the best of the other browsers.
    for key, name in SUITES.items():
        row = conf.get(key, {})
        tests = script if key in SCRIPT else gliss
        score = row.get("ours")
        others = [row[b] for b in alike(key, row) if b != "ours" and row[b]] if row else []
        if score is None or not others:
            tests.append(badge(name, "no result yet" if not row else "does not finish yet", "lightgrey", table(key) if others else "#podium"))
            continue
        best = min(others) if key in LOWER else max(others)
        share = (best / score if score else 0) if key in LOWER else score / best
        unit = "%" if key in ("css3test", "es262", "esnext") else " ms" if key in LOWER else ""
        tests.append(badge(name, f"#{placed(key, row)}, {score:,}{unit} (best: {best:,}{unit})", grade(share), table(key)))
    zoo = load("zoo.json")
    if zoo:
        brio, best = zoo["brio"], max(e["score"] for e in zoo["engines"])
        place = 1 + sum(e["score"] > brio["score"] for e in zoo["engines"])
        here = "#brio-among-the-javascript-engines"
        script.append(badge("JS engines zoo", f"#{place}, {brio['score']:,} (best: {best:,})", grade(brio["score"] / best), here))
        for key, name in (("es5", "ES1 to ES5"), ("es6", "ES6"), ("later", "ES2016+")):
            script.append(badge(name, f"{int(brio[key] * 1000) / 10:g}%", grade(brio[key]), here))
    covered = load("coverage.json")
    if covered:
        share = covered["lines"]
        state.append(badge("coverage", f"{share:.0f}%", "brightgreen" if share >= 90 else "yellowgreen" if share >= 70 else "yellow" if share >= 40 else "orange", "#results"))
    sizes = [r["browsers"]["ours"]["install_bytes"] for r in map(load, ("bench-windows.json", "bench-linux.json", "bench-darwin.json")) if r.get("browsers", {}).get("ours")]
    if sizes:
        state.append(badge("install size", f"{sum(sizes) / len(sizes) / 1048576:.1f} MB", "informational", table("size")))
    count = lines_of_code()
    code = [badge("lines of code", f"{sum(count.values()):,}", "informational", REPO)]
    for ext, n in sorted(count.items(), key=lambda x: -x[1]):
        name, colour, logo, _ = LANGUAGES[ext]
        code.append(badge(name, f"{n:,}", colour, f"{REPO}/search?l={quote(name)}", logo))

    readme = ROOT / "README.md"
    text = readme.read_text(encoding="utf-8")
    if START not in text or END not in text:
        sys.exit("README.md has no badge markers")
    named = lambda title, what, colour, link, row: ["**" + title + "**, " + what + "<br>", badge(title, "from scratch", colour, link), *row]
    rows = (
        state,
        named("Gliss", "the rendering engine", "6a4be0", "ROADMAP.md", gliss),
        named("Brio", "the JavaScript engine", "f2664f", "#brio-among-the-javascript-engines", script),
        code,
    )
    section = "\n\n".join("\n".join(row) for row in rows if row)
    text = text[: text.index(START)] + START + "\n" + section + "\n" + text[text.index(END):]
    readme.write_text(text, encoding="utf-8", newline="\n")
    print("badges:", ", ".join(f"{LANGUAGES[e][0]} {n:,}" for e, n in count.items()))


if __name__ == "__main__":
    main()
