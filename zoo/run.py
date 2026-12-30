#!/usr/bin/env python3
"""Compare Brio with the engines of the JavaScript engines zoo (https://zoo.js.org/), by the zoo's own
tests (https://github.com/ivankra/javascript-zoo), and write results/zoo.json.

  python zoo/run.py --brio target/release/brio

The zoo's scores are from a machine of its own. To get ours on the same scale, QuickJS-NG, whose zoo
score is known, runs next to Brio, benchmark by benchmark: how much faster or slower it is here than
there tells how much faster or slower this machine is.
"""
import argparse
import concurrent.futures
import json
import math
import os
import platform
import re
import statistics
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
WORK = ROOT / "zoo" / "work"
OUT = ROOT / "results" / "zoo.json"
REPO = "https://github.com/ivankra/javascript-zoo.git"
REVISION = "a17d4e0aabe52719fab1074f4b566d16d08a563c"
ENGINES = "https://zoo.js.org/engines.json"
# The release closest to the version in the zoo.
REFERENCE = "https://github.com/quickjs-ng/quickjs/releases/download/v0.12.1/"
PARTS = ["Richards", "DeltaBlue", "Crypto", "RayTrace", "EarleyBoyer", "RegExp", "Splay", "NavierStokes"]
GROUP = re.compile(r"^// compat-table: (.*) \((tiny|small|medium|large)\) > ", re.M)
SIZE = {"tiny": 1, "small": 2, "medium": 4, "large": 8}


def fetch(url, to):
    subprocess.run(["curl", "-sSfL", "--retry", "3", "--max-time", "120", "-o", str(to), url], check=True)


def prepare():
    WORK.mkdir(parents=True, exist_ok=True)
    zoo = WORK / "javascript-zoo"
    if not zoo.is_dir():
        subprocess.run(["git", "init", "-q", str(zoo)], check=True)
        subprocess.run(["git", "-C", str(zoo), "fetch", "-q", "--depth=1", REPO, REVISION], check=True)
        subprocess.run(["git", "-C", str(zoo), "checkout", "-q", "FETCH_HEAD"], check=True)
    fetch(ENGINES, WORK / "engines.json")
    return zoo


def reference():
    name = {"Linux": "qjs-linux-x86_64", "Windows": "qjs-windows-x86_64.exe", "Darwin": "qjs-darwin-" + platform.machine()}[platform.system()]
    exe = WORK / name
    if not exe.is_file():
        fetch(REFERENCE + name, exe)
        exe.chmod(0o755)
    return exe


def bench(exe, file):
    """Scores by benchmark name."""
    try:
        out = subprocess.run([str(exe), str(file)], capture_output=True, text=True, timeout=120, stdin=subprocess.DEVNULL).stdout
    except subprocess.TimeoutExpired:
        return {}
    return {n: float(v) for n, v in re.findall(r"^(\w+): ([\d.]+)$", out, re.M) if n in PARTS}


def mean(values):
    values = list(values)
    return math.exp(sum(math.log(v) for v in values) / len(values))


def middle(runs):
    return {p: statistics.median(r[p] for r in runs) for p in PARTS if all(p in r for r in runs)}


def conformance(exe, zoo):
    """Shares of the tests passed, counted the way the zoo does."""
    base = zoo / "conformance"
    sets = {"es1": "es1", "es3": "es3", "es5": "es5"}
    sets |= {f"kangax-es{y}": f"compat-table/es{y}" for y in ["6", *range(2016, 2026)]}
    files = {k: sorted((base / d).rglob("*.js")) for k, d in sets.items()}

    def run(f):
        try:
            p = subprocess.run([str(exe), str(f)], capture_output=True, timeout=30, stdin=subprocess.DEVNULL)
        except subprocess.TimeoutExpired:
            return False
        return f"{f.name}: OK" in p.stdout.decode("utf-8", "replace")

    share, tally, failed = {}, {}, []
    with concurrent.futures.ThreadPoolExecutor(os.cpu_count() or 2) as pool:
        for k, l in files.items():
            passed = list(pool.map(run, l))
            failed += [f"{sets[k]}/{f.name}" for f, ok in zip(l, passed) if not ok]
            groups = [GROUP.search(f.read_text(encoding="utf-8", errors="replace")) if k.startswith("kangax") else None for f in l]
            count = {}
            for g in groups:
                if g:
                    count[g[1]] = count.get(g[1], 0) + 1
            weight = [SIZE[g[2]] / count[g[1]] if g else 1 for g in groups]
            tally[k] = (sum(w for w, ok in zip(weight, passed) if ok), sum(weight))
            share[k] = round(tally[k][0] / tally[k][1], 4)

    def both(keys):
        t = [tally[k] for k in keys]
        return round(sum(a for a, _ in t) / sum(b for _, b in t), 4)

    share["es1-es5"] = both(["es1", "es3", "es5"])
    share["kangax-es2016plus"] = both([f"kangax-es{y}" for y in range(2016, 2026)])
    return share, failed


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--brio", default=str(ROOT / "target" / "release" / ("brio.exe" if os.name == "nt" else "brio")))
    ap.add_argument("--runs", type=int, default=5)
    ap.add_argument("--out", default=str(OUT))
    ap.add_argument("--fetch", action="store_true", help="only fetch the tests; `cargo test -p brio` then runs them as well")
    args = ap.parse_args()
    zoo = prepare()
    if args.fetch:
        return
    engines = json.loads((WORK / "engines.json").read_text(encoding="utf-8"))

    def entry(e):
        """The zoo's figures for the plain build of an engine: of the benchmarks that it can do,
        as long as those are half of them."""
        for b in e.get("bench") or []:
            if b.get("arch") == "amd64" and not b.get("variant"):
                parts = {p: b[p] for p in PARTS if isinstance(b.get(p), (int, float)) and b[p] > 0}
                if len(parts) >= len(PARTS) / 2:
                    return parts

    there = next(entry(e) for e in engines if e["id"] == "quickjs-ng")
    ref = reference()
    file = zoo / "bench" / "v8-v7.js"
    ours, theirs = [], []
    for i in range(args.runs):
        ours.append(bench(args.brio, file))
        theirs.append(bench(ref, file))
        print(f"run {i + 1}: Brio {ours[-1]}\n       QuickJS-NG {theirs[-1]}", flush=True)
    raw, here = middle(ours), middle(theirs)
    if len(raw) < len(PARTS) or len(here) < len(PARTS) / 2:
        raise SystemExit("a benchmark did not finish")
    # Where the reference has no figure, the others say how fast this machine is.
    usual = mean(there[p] / here[p] for p in here)
    scaled = {p: round(raw[p] * (there[p] / here[p] if p in here else usual)) for p in PARTS}
    share, failed = conformance(args.brio, zoo)
    print("conformance", share, "\nfailed:", *failed, sep="\n  ")

    table = []
    for e in engines:
        parts = entry(e)
        if parts:
            c = e.get("conformance") or {}
            table.append({"name": e["title"], "url": e.get("homepage") or e.get("repository") or "", "language": e.get("language") or "", "jit": bool(e.get("jit")), "score": round(mean(parts.values())), "all": len(parts) == len(PARTS),
                          "es5": c.get("es1-es5"), "es6": c.get("kangax-es6"), "later": c.get("kangax-es2016plus")})
    table.sort(key=lambda e: -e["score"])
    result = {
        "brio": {"score": round(mean(scaled.values())), "parts": scaled, "raw": raw, "raw_score": round(mean(raw.values())),
                 "es5": share["es1-es5"], "es6": share["kangax-es6"], "later": share["kangax-es2016plus"], "conformance": share},
        "reference": {"name": "QuickJS-NG", "raw": here, "raw_score": round(mean(here.values())), "zoo_score": round(mean(there.values()))},
        "engines": table[:60],
    }
    Path(args.out).write_text(json.dumps(result, indent=1) + "\n", encoding="utf-8", newline="\n")
    place = 1 + sum(e["score"] > result["brio"]["score"] for e in table)
    print(f"\nBrio: {result['brio']['score']} on the zoo's scale ({result['brio']['raw_score']} here), place {place} of {len(table) + 1}")


if __name__ == "__main__":
    main()
