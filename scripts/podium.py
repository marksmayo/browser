#!/usr/bin/env python3
"""Build the medal podium in README.md from measured results and the feature list.

Inputs
  results/bench-<os>.json    written by bench/run.py (one per operating system)
  results/conformance.json   written by conformance/run.py
  results/sites.json         written by bench/sites.py
  features/features.json     hand-curated feature events

Measured events are ranked: gold, silver and bronze go to the best three
browsers (ties share a medal). Feature events award gold for having the
feature and silver for having it partly. A feature that we and at least one
other browser have in full is not an event: it earns nobody a medal, and is
counted but left out of the table. Nor is one that only we have in full: those
are a list of their own. Browsers are placed by the share of golds in the events
each could win, which leaves out those it could not be run or measured in.

The section between the podium markers in README.md is replaced, and so is
that between the stands markers: a ranking table for every test and benchmark,
one row a browser, from the same events and by the same rules of placing.
"""
import json
import re
import statistics
import sys
from pathlib import Path

import stage

ROOT = Path(__file__).resolve().parent.parent
BROWSERS = ["ours", "chrome", "firefox", "edge", "safari", "opera"]
NAME = {"ours": "Swish", "chrome": "Chrome", "firefox": "Firefox", "edge": "Edge", "safari": "Safari", "opera": "Opera"}
# With its logo, for the tables.
LOGO = {b: f'<img src="docs/logos/{b}.png" width="20" alt=""> {n}' for b, n in NAME.items()}
GOLD, SILVER, BRONZE = "\U0001F947", "\U0001F948", "\U0001F949"
MEDALS = [GOLD, SILVER, BRONZE]
START, END = "<!-- podium:start -->", "<!-- podium:end -->"
PAGES = {
    "blank": "blank page",
    "article": "long article",
    "table": "1,500-row table",
    "floats": "600 floats",
    "nested": "deeply nested boxes",
    "big": "55,000-node document",
    "script": "3,000 rows built by JavaScript",
    "selectors": "1,500 style rules on 4,000 elements",
    "positioned": "1,500 overlapping positioned boxes",
    "inline": "18,000 inline spans and links",
    "images": "200 PNG images",
    "forms": "1,200 form controls",
    "compute": "JavaScript computation (sieve, sort, strings, JSON)",
    "query": "DOM queries and updates from JavaScript",
}


def load(path):
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None


# Tests whose result depends on how fast the machine is.
TIMED = ("octane", "speedometer", "jetstream", "motionmark", "kraken", "ares6")


def load_sites():
    """The tour of popular sites, with the browsers that made it on a Mac. Returns it and those browsers."""
    data, mac = load(ROOT / "results" / "sites.json"), load(ROOT / "results" / "sites-mac.json")
    apart = set()
    if data and mac and mac["sites"] == data["sites"]:
        for b in ("safari", "opera"):
            if mac["browsers"].get(b) and not data["browsers"].get(b):
                data["browsers"][b] = mac["browsers"][b]
                data["versions"][b] = mac["versions"].get(b)
                apart.add(b)
    return data, apart


def load_conformance():
    """The conformance results, each with "apart": the browsers whose result here is from a Mac; and "mac": all that was measured there."""
    data = load(ROOT / "results" / "conformance.json") or {}
    mac = load(ROOT / "results" / "conformance-mac.json") or {}
    for test, row in data.items():
        row["apart"] = set()
        row["mac"] = mac.get(test) or {}
        for b in ("safari", "opera"):
            if mac.get(test, {}).get(b) is not None and row.get(b) is None:
                row[b] = mac[test][b]
                row.setdefault("versions", {})[b] = mac[test]["versions"].get(b)
                row["apart"].add(b)
    return data


def rank(values, higher_is_better):
    """values: {browser: number or None}. Returns {browser: place (1-based)}; ties share a place."""
    scored = {b: v for b, v in values.items() if v is not None}
    order = sorted(scored, key=lambda b: scored[b], reverse=higher_is_better)
    places = {}
    for i, b in enumerate(order):
        places[b] = places[order[i - 1]] if i and scored[order[i - 1]] == scored[b] else i + 1
    return places


def heading(name, more=0):
    return f"| **{name}** |" + " |" * (len(BROWSERS) + more)


def driven(benches):
    """The browsers whose speed and memory were measured by steering them through WebDriver."""
    return {b for bench in benches for page in bench["pages"].values() for b, r in page.items() if r and r.get("driven")}


def measured_events():
    events = []
    benches = [b for b in (load(p) for p in sorted((ROOT / "results").glob("bench-*.json"))) if b]
    systems = ", ".join(sorted({b["os"].split()[0].replace("Darwin", "macOS") for b in benches}))

    def mean_over_os(getter, zero_ok=False):
        out = {}
        for b in BROWSERS:
            vals = [v for v in (getter(bench, b) for bench in benches) if v or (zero_ok and v is not None)]
            out[b] = statistics.mean(vals) if vals else None
        return out

    before = len(events)
    if benches:
        pages = [p for p in PAGES if any(p in b["pages"] for b in benches)]
        if any(b.get("startup") for b in benches):
            def s(bench, b):
                r = bench.get("startup", {}).get(b)
                return r["median_ms"] if r and r["ok"] else None
            events.append({"group": "Speed", "event": "Start-up: launch to a window on the screen", "values": mean_over_os(s), "fmt": "{:.0f} ms", "higher": False, "startup": True})
        for page in pages:
            def t(bench, b, page=page):
                r = bench["pages"].get(page, {}).get(b)
                return r["median_ms"] if r and r["ok"] else None
            events.append({"group": "Speed", "event": f"Launch to pixels: {PAGES[page]}", "values": mean_over_os(t), "fmt": "{:.0f} ms", "higher": False})
        for page in pages:
            def m(bench, b, page=page):
                r = bench["pages"].get(page, {}).get(b)
                return r["uss"] / 1048576 if r and r["ok"] and r["uss"] else None
            events.append({"group": "Memory", "event": f"Peak memory: {PAGES[page]}", "values": mean_over_os(m), "fmt": "{:.0f} MB", "higher": False})

        def size(bench, b):
            info = bench["browsers"].get(b)
            return info["install_bytes"] / 1048576 if info else None
        events.append({"group": "Footprint", "event": "Install size", "values": mean_over_os(size), "fmt": "{:.1f} MB", "higher": False, "column": "Install size"})

        # Measured while showing the largest page, where each browser is working hardest.
        def big(field, scale):
            def get(bench, b):
                r = bench["pages"].get("big", {}).get(b)
                return r[field] / scale if r and r["ok"] and field in r else None
            return get
        if any("procs" in r for b in benches for r in b["pages"].get("big", {}).values()):
            events.append({"group": "Footprint", "event": "Processes started to show one page", "values": mean_over_os(big("procs", 1)), "fmt": "{:.0f}", "higher": False, "column": "Processes"})
            events.append({"group": "Footprint", "event": "CPU time to show the 55,000-node document", "values": mean_over_os(big("cpu_ms", 1)), "fmt": "{:.0f} ms", "higher": False, "column": "CPU time"})
            events.append({"group": "Footprint", "event": "Disk written by a first run (new profile)", "values": mean_over_os(big("disk", 1048576), zero_ok=True), "fmt": "{:.1f} MB", "higher": False, "column": "Written"})

    for e in events[before:]:
        e["unmeasured"] = ("safari",) if e["event"] == "Install size" else ("safari", "opera")
        if e["event"] != "Install size" and not e.get("startup"):
            e["apart"] = driven(benches)
            # The driver is not counted in Opera's memory or processes: those are held against the rest's.
            if e["group"] == "Memory" or e.get("column") == "Processes":
                e["apart"] -= {"opera"}
                e["unmeasured"] = ("safari",)

    sites, apart = load_sites()
    if sites:
        n = len(sites["sites"])
        tours = {b: sites["browsers"].get(b) for b in BROWSERS}
        good = {b: [not r["error"] for r in t] if t else None for b, t in tours.items()}

        def longest(flags):
            best = run = 0
            for ok in flags:
                run = run + 1 if ok else 0
                best = max(best, run)
            return best
        events.append({"group": "Popular sites", "event": f"Sites loaded without an error (of the {n} most popular)", "values": {b: sum(g) if g else None for b, g in good.items()}, "fmt": "{:.0f}", "higher": True, "column": "Sites"})
        events.append({"group": "Popular sites", "event": "Most sites in a row without an error", "values": {b: longest(g) if g else None for b, g in good.items()}, "fmt": "{:.0f}", "higher": True, "column": "Sites in a row"})
        # Compared over the sites that every browser loaded, so that failing fast gains nothing.
        both = [i for i in range(n) if all(g[i] for g in good.values() if g)]
        if both:
            middle = {b: statistics.median(t[i]["ms"] for i in both) / 1000 if t else None for b, t in tours.items()}
            events.append({"group": "Popular sites", "event": f"Median time to load a site ({len(both)} that all of them loaded)", "values": middle, "fmt": "{:.1f} s", "higher": False, "apart": apart, "column": "Median time"})

    conf = load_conformance()
    passed = []
    if conf:
        for test, label, out_of in (("acid3", "Acid3", 100), ("html5test", "HTML5test", 555)):
            row = conf.get(test)
            if row:
                # A score of zero means the test could not run: no placing.
                vals = {b: (row.get(b) or None) for b in BROWSERS}
                events.append({"group": "Conformance", "event": f"{label} score (out of {out_of})", "values": vals, "fmt": "{:.0f}", "higher": True, "unplaced": "0", "test": test})
        # Public suites and Web Platform Test subsets; a browser that produced no result is not placed.
        for test, label, fmt in (
            ("css3test", "CSS3 Test (percent of CSS features recognised)", "{:.0f}%"),
            ("wpt-dom", "Web Platform Tests: DOM subset (subtests passed)", "{:.0f}"),
            ("wpt-webrtc", "Web Platform Tests: WebRTC subset (subtests passed)", "{:.0f}"),
            ("browseraudit", "BrowserAudit (security tests passed)", "{:.0f}"),
            ("octane", "Octane 2.0 JavaScript score", "{:.0f}"),
            ("speedometer", "Speedometer 3.1 (runs per minute)", "{:.1f}"),
            ("jetstream", "JetStream 3 (JavaScript and WebAssembly)", "{:.1f}"),
            ("motionmark", "MotionMark 1.3.2 (animation)", "{:.1f}"),
            ("kraken", "Kraken 1.1 (Mozilla's JavaScript suite)", "{:.0f} ms"),
            ("ares6", "ARES-6 (newer JavaScript)", "{:.1f} ms"),
            ("badssl", "badssl.com (servers with good and bad security, treated as they should be)", "{:.0f}"),
            ("wpt-css", "Web Platform Tests: CSS subset (subtests passed)", "{:.0f}"),
            ("wpt-csp", "Web Platform Tests: Content Security Policy subset (subtests passed)", "{:.0f}"),
            ("wpt-idb", "Web Platform Tests: IndexedDB subset (subtests passed)", "{:.0f}"),
            ("es262", "ECMA-262, the ECMAScript standard (one in ten of the tests of test262)", "{:.2f}%"),
            ("esnext", "ES.Next (test262's tests of proposals at stage 3)", "{:.2f}%"),
        ):
            row = conf.get(test)
            if row and any(row.get(b) for b in BROWSERS):
                vals = {b: (row.get(b) or None) for b in BROWSERS}
                events.append({"group": "Conformance", "event": label, "values": vals, "fmt": fmt, "higher": not fmt.endswith(" ms"), "apart": row["apart"] if test in TIMED else (), "test": test, "mac": row["mac"],
                               "ran": [b for b, v in (row.get("versions") or {}).items() if v and b not in row["apart"]],
                               # Run, though on a Mac, where what is measured has nothing to do with the machine.
                               "tried": [] if test in TIMED else [b for b, v in (row["mac"].get("versions") or {}).items() if v]})
        for test, label in (("acid1", "Acid1"), ("acid2", "Acid2")):
            row = conf.get(test)
            if row:
                # Visual tests: pass means matching the reference render apart from font anti-aliasing,
                # which alone costs a few percent between engines (Firefox against Chrome is about 98%).
                ok = {b: row.get(b) is not None and row[b] >= 95.0 for b in BROWSERS}
                passed.append((label, ok, row))
    return events, passed, systems


TESTS = {"acid1": "Acid1", "acid2": "Acid2", "acid3": "Acid3", "html5test": "HTML5test", "css3test": "CSS3 Test", "wpt-dom": "Web Platform Tests: DOM",
         "wpt-webrtc": "Web Platform Tests: WebRTC", "octane": "Octane 2.0", "speedometer": "Speedometer 3.1", "jetstream": "JetStream 3",
         "motionmark": "MotionMark 1.3.2", "browseraudit": "BrowserAudit", "kraken": "Kraken 1.1", "ares6": "ARES-6", "badssl": "badssl.com",
         "wpt-css": "Web Platform Tests: CSS", "wpt-csp": "Web Platform Tests: CSP", "wpt-idb": "Web Platform Tests: IndexedDB",
         "es262": "ECMA-262 (test262)", "esnext": "ES.Next (test262, proposals at stage 3)"}


# What the figure of each test is, for the head of its column in a table of its own.
COLUMN = {"acid3": "Score (of 100)", "html5test": "Score (of 555)", "css3test": "CSS features recognised", "wpt-dom": "Subtests passed",
          "wpt-webrtc": "Subtests passed", "wpt-css": "Subtests passed", "wpt-csp": "Subtests passed", "wpt-idb": "Subtests passed",
          "browseraudit": "Security tests passed", "badssl": "Servers treated as they should be", "octane": "Score", "speedometer": "Runs per minute",
          "jetstream": "Score", "motionmark": "Score", "kraken": "Time", "ares6": "Time",
          "es262": "Tests passed", "esnext": "Tests passed"}
# Said under the tables in which a result has the mark.
DAGGER = "\u2020 Measured apart from the rest, so shown but not ranked: run on a Mac, which is another machine, or, for speed and memory, steered through WebDriver, whose own start is in the time."


def anchor(test):
    """The name of the place in README.md where the table of a test is; its badge leads there."""
    return f"rank-{test}"


def ranking(title, columns, e, more=None, among=BROWSERS, at=None):
    """A table of the browsers in the order of their places in one event, ours in bold; `more` gives each browser its further cells.

    `at` is the test whose badge leads here.

    Places are those of rank(): ties share one. A result from another machine comes after the ranked ones with its mark,
    and a browser without a result comes last; neither has a place."""
    apart = e.get("apart", ())
    values = e["values"]
    places = rank({b: v for b, v in values.items() if b not in apart}, e["higher"])

    def order(b):
        if b in places:
            return (0, places[b])
        return (1, 0) if b in apart and values[b] is not None else (2, 0)
    out = [f'<a id="{anchor(at)}"></a>', ""] if at else []
    out += [f"**{title}**", "", "| Place | Browser | " + " | ".join(columns) + " |", "|---:|---|" + "---:|" * len(columns)]
    for b in sorted(among, key=order):
        if b in places:
            place, value = str(places[b]), e["fmt"].format(values[b])
        elif b in apart and values[b] is not None:
            place, value = "\u2013", e["fmt"].format(values[b]) + "\u2020"
        else:
            place, value = "\u2013", "not measured" if b in e.get("unmeasured", ()) else e.get("unplaced", "no result")
        cells = [place, LOGO[b], value] + (more(b) if more else [])
        if b == "ours":
            cells = [f"**{place}**", LOGO[b].replace(NAME[b], f"**{NAME[b]}**")] + [f"**{c}**" if c else c for c in cells[2:]]
        out.append("| " + " | ".join(cells) + " |")
    return out + [""]


def marked(lines):
    """Is there a result from another machine among these lines?"""
    return any("\u2020 |" in line or "\u2020** |" in line for line in lines)


def folded(summary, tables):
    """Tables that are shown when asked for."""
    lines = [line for t in tables for line in t]
    if not lines:
        return []
    return [f"<details><summary>{summary} ({len(tables)} tables)</summary>", "", *lines, *([DAGGER, ""] if marked(lines) else []), "</details>", ""]


def where_it_stands(events, visual):
    """A ranking table for every test and benchmark, from the same events as the medals."""
    benches = [b for b in (load(p) for p in sorted((ROOT / "results").glob("bench-*.json"))) if b]
    systems = ", ".join(sorted({b["os"].split()[0].replace("Darwin", "macOS") for b in benches}))
    by_test = {e["test"]: e for e in events if "test" in e}
    out = []

    def table(test):
        e = by_test.get(test)
        return ranking(TESTS[test], [COLUMN[test]], e, at=test) if e else []

    def by_system(test):
        """Two tables for a test that depends on the speed of the machine: the browsers run on Linux, and those run on a Mac."""
        e = by_test.get(test)
        if not e:
            return []
        out = []
        mac = e["mac"]
        here = {b: v for b, v in e["values"].items() if b not in e["apart"]}
        there = {b: mac.get(b) or None for b in BROWSERS}
        for system, values, ran in (("Linux", here, set(e["ran"])), ("a Mac", there, {b for b, v in (mac.get("versions") or {}).items() if v})):
            if any(values.values()):
                # Ours is always there; another browser only where it was run.
                among = [b for b in BROWSERS if b in ran or b == "ours"]
                own = {"values": {b: values.get(b) for b in BROWSERS}, "fmt": e["fmt"], "higher": e["higher"], "unmeasured": set(BROWSERS) - ran}
                out += ranking(f"{TESTS[test]} on {system}", [COLUMN[test]], own, among=among, at=None if out else test)
        return out

    # The pictures, then the scores.
    out += ["### Conformance", ""]
    for label, ok, row in visual:
        e = {"values": {b: row.get(b) for b in BROWSERS}, "fmt": "{:.2f}%", "higher": True}
        out += ranking(label, ["Pixels as in Chrome's picture", "Passes"], e, lambda b, ok=ok, row=row: ["" if row.get(b) is None else "yes" if ok[b] else "no"], at=label.lower())
    if visual:
        out += ["Each browser's picture of the page is laid over Chrome's, which is why Chrome has all of its pixels. 95% and over passes: "
                "between engines, font anti-aliasing accounts for the last few.", ""]
    out += table("acid3") + table("html5test")
    known = ("css3test", "wpt-dom", "wpt-css", "wpt-csp", "wpt-idb", "wpt-webrtc", "browseraudit", "badssl", "es262", "esnext")
    out += [line for test in known for line in table(test)]
    if marked(out):
        out += [DAGGER, ""]
    timed = [t for t in (by_system(test) for test in TIMED) if t]
    if timed:
        out += ["### Benchmark suites", ""]
        out += ["These depend on how fast the machine is, so there is a table for each: Linux, and a Mac, which is the only place Safari runs. "
                "Each ranks the browsers that were run on that machine; a figure in one is not to be held against a figure in the other.", ""]
        out += [line for t in timed for line in t]

    def spread(field, scale):
        """What each browser has in a field, over all pages and systems."""
        v = {b: [] for b in BROWSERS}
        for bench in benches:
            for page in bench["pages"].values():
                for b, r in page.items():
                    if b in v and r and r.get("ok") and r.get(field):
                        v[b].append(r[field] / scale)
        return v

    def ends(v, fmt):
        return lambda b: [fmt.format(min(v[b])), fmt.format(max(v[b]))] if v[b] else ["", ""]

    def middle(v, fmt, fair=()):
        return {"values": {b: statistics.median(x) if x else None for b, x in v.items()}, "fmt": fmt, "higher": False, "unmeasured": ("safari", "opera"), "apart": driven(benches) - set(fair)}
    pages = len({p for bench in benches for p in bench["pages"]})
    speed, memory = spread("median_ms", 1), spread("uss", 1048576)
    if speed["ours"] or memory["ours"]:
        out += ["### Speed, memory and size", ""]
    if speed["ours"]:
        out += ranking("Speed", ["Median", "Fastest", "Slowest"], middle(speed, "{:.0f} ms"), ends(speed, "{:.0f} ms"))
        out += [f"The time from launching the browser to the pixels of a page, over the {pages} benchmark pages on each system ({systems}): "
                "the median of them, and the fastest and the slowest. Each page has its own row in the measured events above.", ""]
    start = next((e for e in events if e.get("startup")), None)
    if start and start["values"].get("ours") is not None:
        starts = {b: [bench["startup"][b][k] for bench in benches if (bench.get("startup") or {}).get(b) for k in ("min_ms", "max_ms")] for b in BROWSERS}
        out += ranking("Start-up", ["Mean", "Fastest", "Slowest"], start, ends(starts, "{:.0f} ms"))
        out += [f"The time from launching the browser as its user does, with a new profile, to its window being on the screen, over the systems ({systems}). "
                "No page is asked for and no picture is taken, so every browser is measured the same way.", ""]
    if memory["ours"]:
        out += ranking("Memory", ["Median", "Least", "Most"], middle(memory, "{:.0f} MB", ("opera",)), ends(memory, "{:.0f} MB"))
        out += ["The most memory unique to the process tree while showing each of the same pages.", ""]
    size = next((e for e in events if e["event"] == "Install size"), None)
    if size:
        sizes = {b: [bench["browsers"][b]["install_bytes"] / 1048576 for bench in benches if (bench["browsers"].get(b) or {}).get("install_bytes")] for b in BROWSERS}
        out += ranking("Install size", ["Mean", "Smallest", "Largest"], size, ends(sizes, "{:.0f} MB"), at="size")
        out += [f"Over the systems ({systems}). Safari's engine is part of macOS, so its size cannot be told apart.", ""]
    rest = [ranking(e["event"], [e["column"]], e) for e in events if "column" in e and e is not size]
    out += folded("Footprint of one page, and the most popular sites", rest)
    while out and not out[-1]:
        out.pop()
    return out


def versions_tested():
    """A table of the browser versions behind each result."""
    rows = []

    def add(what, versions, date):
        # "Google Chrome 148.0.7778.97 beta" -> "148.0.7778.97"; ours keeps its commit.
        def short(b):
            v = versions.get(b) or ""
            m = re.search(r"\d+(?:\.\d+)+(?: \([0-9a-f]{7}\))?", v)
            return m.group(0) if m else v or "not recorded"
        if versions:
            rows.append(f"| {what} | " + " | ".join(short(b) for b in BROWSERS) + f" | {date or ''} |")

    for path in sorted((ROOT / "results").glob("bench-*.json")):
        bench = load(path)
        if bench:
            system = bench["os"].split()[0].replace("Darwin", "macOS")
            add(f"Speed, memory and footprint ({system})", {b: i["version"] for b, i in bench["browsers"].items()}, bench.get("date"))
    sites, _ = load_sites()
    if sites:
        add("Popular sites", sites.get("versions"), sites.get("date"))
    conf = load_conformance()
    for test, row in conf.items():
        name, versions = TESTS.get(test, test), row.get("versions") or {}
        if test in TIMED and row["mac"]:
            add(f"{name} (Linux)", {b: v for b, v in versions.items() if b not in row["apart"]}, row.get("date"))
            add(f"{name} (macOS)", row["mac"].get("versions"), row["mac"].get("date"))
        else:
            add(name, versions, row.get("date"))
    if not rows:
        return []
    return ["<details><summary>Browser versions tested, for each test</summary>", "", "| Test | " + " | ".join(LOGO[b] for b in BROWSERS) + " | Date |",
            "|---|" + "---|" * (len(BROWSERS) + 1), *rows, "", "</details>", ""]


def shared(full):
    """Do we have it in full, and somebody else too? full: {browser: bool}."""
    return full["ours"] and any(full[b] for b in BROWSERS if b != "ours")


def main():
    events, visual, systems = measured_events()
    features = load(ROOT / "features" / "features.json")["events"]
    # Medals by kind of event; the placings count them all.
    kinds = {}
    # How many events there are for each to win: not those it could not be run or measured in.
    open_to = dict.fromkeys(BROWSERS, 0)

    def award(kind, b, place):
        kinds.setdefault(kind, {b: [0, 0, 0] for b in BROWSERS})[b][place] += 1


    rows = []
    group = None
    for e in events:
        # A time from another kind of machine is shown, but not ranked against the rest.
        apart = e.get("apart", ())
        places = rank({b: v for b, v in e["values"].items() if b not in apart}, e["higher"])
        cells = []
        for b in BROWSERS:
            # To be run and come to nothing is to lose.
            open_to[b] += b == "ours" or b in places or (b not in apart and b in (*e.get("ran", ()), *e.get("tried", ())))
            p = places.get(b)
            if p is None and b in apart and e["values"][b] is not None:
                cells.append(e["fmt"].format(e["values"][b]) + "\u2020")
                continue
            if p is None:
                cells.append("not measured" if b in e.get("unmeasured", ()) else e.get("unplaced", "no result"))
                continue
            value = e["fmt"].format(e["values"][b])
            if p <= 3:
                award(e["group"], b, p - 1)
                value = f"{MEDALS[p - 1]} {value}"
            elif e["group"] == "Conformance":
                # Every browser with a score has its place said, not only the first three.
                value = f"{p}th \u00b7 {value}"
            cells.append(value)
        if e["group"] != group:
            group = e["group"]
            rows.append(heading(group))
        rows.append(f"| {e['event']} | " + " | ".join(cells) + " |")

    feature_rows = []
    alone = []
    ticked = 0
    category = None
    categories = list(dict.fromkeys(f["category"] for f in features))
    for f in sorted(features, key=lambda f: categories.index(f["category"])):
        tick = shared({b: f[b] == "gold" for b in BROWSERS})
        ticked += tick
        if f["ours"] == "gold" and not tick:
            # Nor is what nobody else has in full a contest.
            partly = [NAME[b] for b in BROWSERS if f[b] == "silver"]
            said = [f["note"]] if f.get("note") else []
            said += [f"partly so in {', '.join(partly[:-1])} and {partly[-1]}" if len(partly) > 1 else f"partly so in {partly[0]}"] if partly else []
            alone.append(f"- **{f['event']}**" + (f" ({'; '.join(said)})" if said else ""))
            continue
        for b in BROWSERS if not tick else []:
            open_to[b] += 1
            if f[b] == "gold":
                award("Features", b, 0)
            elif f[b] == "silver":
                award("Features", b, 1)
        if tick:
            # What we and another have in full is no contest: it is counted, and left out of the table.
            continue
        if f["category"] != category:
            category = f["category"]
            feature_rows.append(heading(category, 1))
        medal = {"gold": GOLD, "silver": SILVER, "none": ""}
        feature_rows.append(f"| {f['event']} | " + " | ".join(medal[f[b]] for b in BROWSERS) + f" | {f.get('note', '')} |")
    headed = False
    for label, ok, _row in visual:
        tick = shared(ok)
        ticked += tick
        if tick:
            continue
        for b in BROWSERS:
            open_to[b] += 1
            if ok[b]:
                award("Rendering tests", b, 0)
        if not headed:
            headed = True
            feature_rows.append(heading("Rendering tests", 1))
        feature_rows.append(f"| {label} renders correctly | " + " | ".join(GOLD if ok[b] else "" for b in BROWSERS) + " | |")

    tally = {b: [sum(k[b][m] for k in kinds.values()) for m in range(3)] for b in BROWSERS}
    # Those that could enter fewer events are not to lose by it: the share of golds places them, then that of silvers and bronzes.
    share = {b: [n / open_to[b] for n in tally[b]] for b in BROWSERS}
    standing = sorted(BROWSERS, key=lambda b: share[b], reverse=True)

    (ROOT / "docs" / "podium.svg").write_text(stage.draw(standing, NAME, tally, kinds), encoding="utf-8", newline="\n")
    told = "; ".join(f"{i + 1}. {NAME[b]}, {tally[b][0]} gold of {open_to[b]}" for i, b in enumerate(standing))
    out = [START, "", "## Podium", ""]
    out += [
        f'<p align="center"><img alt="{told}" src="docs/podium.svg" width="860"></p>',
        "",
        f"| Place | Browser | Score | {GOLD} Gold | {SILVER} Silver | {BRONZE} Bronze | No medal | Events |",
        "|---:|---|---:|---:|---:|---:|---:|---:|",
    ]
    for i, b in enumerate(standing):
        g, s, z = tally[b]
        out.append(f"| {i + 1} | {LOGO[b]} | **{share[b][0]:.0%}** | {g} | {s} | {z} | {open_to[b] - g - s - z} | {open_to[b]} |")
    out += [
        "",
        "The score is the share of golds in the events a browser could win, and places them; then silvers count, then bronzes. An event is open to a browser "
        "if it was ranked there, or was run and came to nothing. It is not if the browser could not be run or measured for it: Safari only exists on a Mac, and is not "
        "measured for speed and memory beside the rest, nor is Opera for speed. Where the medals come from "
        f"({GOLD} / {SILVER} / {BRONZE}):",
        "",
        "| Events | " + " | ".join(LOGO[b] for b in standing) + " |",
        "|---|" + ":---:|" * len(standing),
    ]
    out += [f"| {kind} | " + " | ".join(" / ".join(map(str, won[b])) for b in standing) + " |" for kind, won in kinds.items()]
    out += ["| **All events** | " + " | ".join("**" + " / ".join(map(str, tally[b])) + "**" for b in standing) + " |", ""]

    if rows:
        out += [
            "### Measured events",
            "",
            f"Ranked on results from the CI run ({systems}; averaged where an event ran on more than one system). "
            "Lower is better for time, memory and size; higher is better for scores. In the conformance tests every browser with a score "
            "is ranked: a medal for the first three places, the place itself after that, and browsers with the same score share one. Popular sites and conformance run on Linux, "
            "but Safari only exists on a Mac, and is run there, as Opera is where it cannot be had on Linux: \u2020 marks a result that depends on the speed of that other machine, "
            "which is shown but earns no medal. Safari and Opera cannot be told to load a page and write a picture of it from the command line, "
            "which is how speed and memory are measured: they are steered, and the time that takes keeps their speed out of the ranking, though not Opera's memory; Safari's engine is part of macOS, so its size cannot be told apart.",
            "",
            "| Event | " + " | ".join(LOGO[b] for b in BROWSERS) + " |",
            "|---|" + "---:|" * len(BROWSERS),
        ]
        out += rows
        out.append("")
    sites = load(ROOT / "results" / "sites.json")
    if sites:
        def picture(name, alt):
            return [f'<picture><source media="(prefers-color-scheme: dark)" srcset="docs/{name}-dark.svg"><img alt="{alt}" src="docs/{name}-light.svg"></picture>', ""]
        out += ["### Popular sites", ""]
        out += picture("sites-row", "Time gone by after each of the most popular sites, visited in a row, for each browser")
        out += picture("sites-within", "How many of the most popular sites each browser has loaded within a number of seconds")
        failed = [f"{s} ({r['error']})" for s, r in zip(sites["sites"], sites["browsers"]["ours"]) if r["error"]]
        out += [
            "Each browser visits the sites of `bench/sites.txt` one after another in one session. A site has loaded without error if its server "
            "answered with a page rather than an error and something shows on it. These are live sites reached from a data centre, some of which "
            "turn robots away, so results move a little from run to run.",
            "",
        ]
        if failed:
            out += [f"<details><summary>Sites that failed in Swish ({len(failed)})</summary>", "", ", ".join(failed), "", "</details>", ""]
    out += versions_tested()
    out += [
        "### Feature events",
        "",
        f"{GOLD} has the feature, {SILVER} has it partly, blank means not at all. There is no bronze in a feature event.",
        "",
        f"The {ticked} features that Swish and at least one other browser have in full are not events: they earn no medals and are left out of the table.",
        "",
        "| Event | " + " | ".join(LOGO[b] for b in BROWSERS) + " | Notes |",
        "|---|" + ":---:|" * len(BROWSERS) + "---|",
    ]
    out += feature_rows
    if alone:
        out += ["", "### Only in Swish", "", "None of the other browsers has these in full. With nobody to compete against they are not events, and earn no medals.", ""]
        out += alone
    out += [
        "",
        "The Swish column is kept in step with the code by hand; the other feature columns are curated and may lag "
        "their latest releases. The others are complete browsers with JIT-compiling JavaScript engines, GPU compositors and "
        "sandboxes, so they do far more work at start-up than this engine does yet: the speed and memory medals will get "
        "harder to keep as features land. Generated by `scripts/podium.py`.",
        "",
        END,
    ]
    section = "\n".join(out)

    readme = ROOT / "README.md"
    text = readme.read_text(encoding="utf-8")
    if START in text and END in text:
        text = text[: text.index(START)] + section + text[text.index(END) + len(END):]
    else:
        sys.exit("README.md has no podium markers")
    a, b = "<!-- stands:start -->\n", "<!-- stands:end -->"
    if a in text and b in text:
        text = text[: text.index(a) + len(a)] + "\n".join(where_it_stands(events, visual)) + "\n" + text[text.index(b):]
    readme.write_text(text, encoding="utf-8", newline="\n")
    print("podium:", ", ".join(f"{NAME[b]} {tally[b]}" for b in standing))


if __name__ == "__main__":
    main()
