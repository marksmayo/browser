#!/usr/bin/env python3
"""Write the badges at the top of README.md: build state, test scores, size and lines of code.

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


def main():
    conf = load("conformance.json")
    state = [
        f"[![CI]({REPO}/actions/workflows/ci.yml/badge.svg)]({REPO}/actions/workflows/ci.yml)",
        badge("license", "MIT", "blue", "LICENSE"),
        badge("platforms", "Windows | macOS | Linux", "555", f"{REPO}/actions/workflows/ci.yml"),
        badge("engine", "Gliss, from scratch", "6a4be0", "ROADMAP.md"),
        badge("JavaScript", "Brio, in the making", "f2664f", "ROADMAP.md"),
        f"[![Last commit](https://img.shields.io/github/last-commit/marksmayo/browser)]({REPO}/commits/main)",
    ]
    tests = []
    for key, name in (("acid1", "Acid1"), ("acid2", "Acid2")):
        score = conf.get(key, {}).get("ours")
        if score is not None:
            # The same line as the podium: what is left are differences in font smoothing.
            ok = score >= 95.0
            tests.append(badge(name, "pass" if ok else "fail", "brightgreen" if ok else "red", "#podium"))
    for key, name, most in (("acid3", "Acid3", 100), ("html5test", "HTML5test", 555)):
        score = conf.get(key, {}).get("ours")
        if score is not None:
            share = score / most
            tests.append(badge(name, f"{score}/{most}", "brightgreen" if share >= 1 else "yellowgreen" if share > 0.7 else "yellow" if share > 0.4 else "orange", "#podium"))
    for key, name, unit in (("css3test", "CSS3 Test", "%"), ("speedometer", "Speedometer 3.1", ""), ("octane", "Octane 2.0", "")):
        score = conf.get(key, {}).get("ours")
        if score:
            tests.append(badge(name, f"{score}{unit}", "informational", "#podium"))
    covered = load("coverage.json")
    if covered:
        share = covered["lines"]
        tests.append(badge("coverage", f"{share:.0f}%", "brightgreen" if share >= 90 else "yellowgreen" if share >= 70 else "yellow" if share >= 40 else "orange", "#results"))
    sizes = [r["browsers"]["ours"]["install_bytes"] for r in map(load, ("bench-windows.json", "bench-linux.json", "bench-darwin.json")) if r.get("browsers", {}).get("ours")]
    if sizes:
        tests.append(badge("install size", f"{sum(sizes) / len(sizes) / 1048576:.1f} MB", "informational", "#podium"))
    count = lines_of_code()
    code = [badge("lines of code", f"{sum(count.values()):,}", "informational", REPO)]
    for ext, n in sorted(count.items(), key=lambda x: -x[1]):
        name, colour, logo, _ = LANGUAGES[ext]
        code.append(badge(name, f"{n:,}", colour, f"{REPO}/search?l={quote(name)}", logo))

    readme = ROOT / "README.md"
    text = readme.read_text(encoding="utf-8")
    if START not in text or END not in text:
        sys.exit("README.md has no badge markers")
    section = "\n\n".join("\n".join(row) for row in (state, tests, code) if row)
    text = text[: text.index(START)] + START + "\n" + section + "\n" + text[text.index(END):]
    readme.write_text(text, encoding="utf-8", newline="\n")
    print("badges:", ", ".join(f"{LANGUAGES[e][0]} {n:,}" for e, n in count.items()))


if __name__ == "__main__":
    main()
