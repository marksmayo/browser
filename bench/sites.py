#!/usr/bin/env python3
"""Visit the sites in bench/sites.txt in a row, in one session per browser, and time each.

A site's time runs from asking for it until its load event, pictures included. It counts as loaded
without error if the server answered with a page (not an error status) and something shows on it.
Our browser runs with --visit; Chrome, Firefox and Edge are driven through Selenium. A browser that
crashes or hangs is started again with the next site, and the site counts against it.

Writes results/sites.json. scripts/charts.py draws it.
"""
import argparse
import datetime
import json
import os
import platform
import queue
import re
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "conformance"))
W, H = 1280, 800
LIMIT = 60

# What the browser's own check asks: does a word, a picture or a control show?
SHOWS = """
const e = performance.getEntriesByType('navigation')[0];
const b = document.body;
const seen = n => { const r = n.getBoundingClientRect(); return r.width * r.height > 0; };
return [e && e.responseStatus || 0, !!b && (b.innerText.trim() !== '' || [...document.querySelectorAll('img,svg,canvas,video,iframe,input,button')].some(seen)), document.title, location.href];
"""


def tour_ours(exe, sites):
    out = []
    while len(out) < len(sites):
        with tempfile.NamedTemporaryFile("w", suffix=".txt", delete=False) as f:
            f.write("\n".join(sites[len(out):]))
        p = subprocess.Popen([exe, f"--visit={f.name}", f"--window-size={W},{H}"], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, encoding="utf-8", errors="replace")
        lines = queue.Queue()

        def read(p=p, lines=lines):
            for line in p.stdout:
                lines.put(line)
            lines.put(None)
        threading.Thread(target=read, daemon=True).start()
        while len(out) < len(sites):
            began = time.time()
            try:
                line = lines.get(timeout=LIMIT)
            except queue.Empty:
                out.append({"ms": LIMIT * 1000, "error": "timed out"})
                break
            if line is None:
                out.append({"ms": round((time.time() - began) * 1000), "error": "crashed"})
                break
            r = json.loads(line)
            out.append({"ms": r["ms"], "error": r["error"], "title": r["title"]})
            report("ours", len(out), sites, out[-1])
        p.kill()
        p.wait()
        os.unlink(f.name)
    return out


# The version of each browser that went on the tour.
VERSIONS = {}


def tour_reference(name, sites):
    from run import make_driver, version_of
    from selenium.common.exceptions import TimeoutException, WebDriverException

    def start():
        d = make_driver(name)
        d.set_window_size(W, H)
        d.set_page_load_timeout(LIMIT)
        return d
    d = start()
    VERSIONS[name] = version_of(d)
    out = []
    for site in sites:
        began = time.time()
        error, title, alive = None, "", True
        try:
            d.get(f"https://{site}/")
            while True:
                status, shows, title, _ = d.execute_script(SHOWS)
                if shows or time.time() - began > 20:
                    break
                time.sleep(0.05)
            error = f"HTTP {status}" if status >= 400 else None if shows else "blank page"
        except TimeoutException:
            error = "timed out"
        except WebDriverException as e:
            error = (e.msg or type(e).__name__).splitlines()[0][:120]
            alive = "net::" in error or "about:neterror" in error
        except Exception as e:  # the driver itself went away
            error, alive = type(e).__name__, False
        out.append({"ms": round((time.time() - began) * 1000), "error": error, "title": title})
        report(name, len(out), sites, out[-1])
        if not alive:
            try:
                d.quit()
            except Exception:
                pass
            d = start()
    try:
        d.quit()
    except Exception:
        pass
    return out


# Titles of the pages a site shows instead of itself to visitors it takes for robots.
REFUSAL = re.compile(r"request has been blocked|access denied|attention required|just a moment|robot|captcha|unusual traffic|security check|error 40\d|403 forbidden", re.I)


def refusals(tour):
    """The same rule for every browser: a page that turns the visitor away is not the site."""
    for r in tour:
        if not r["error"] and REFUSAL.search(r.get("title") or ""):
            r["error"] = "turned away"
    return tour


def report(name, n, sites, r):
    print(f"{name:8} {n:3} {sites[n - 1]:22} {r['ms']:7.0f} ms  {r['error'] or 'ok'}", flush=True)


def main():
    # Swish is never run on the profile of whoever runs this.
    os.environ.setdefault("SWISH_PROFILE", tempfile.mkdtemp(prefix="swish-profile-"))
    ap = argparse.ArgumentParser()
    ap.add_argument("--ours", default=str(ROOT / "target" / "release" / ("swish.exe" if os.name == "nt" else "swish")))
    ap.add_argument("--refs", default="chrome,firefox,edge")
    ap.add_argument("--without-ours", action="store_true", help="only the reference browsers")
    ap.add_argument("--first", type=int, default=0, help="only the first so many sites")
    ap.add_argument("--out", default=str(ROOT / "results" / "sites.json"))
    args = ap.parse_args()
    sites = [s for s in (line.strip() for line in (ROOT / "bench" / "sites.txt").read_text().splitlines()) if s and not s.startswith("#")]
    if args.first:
        sites = sites[: args.first]
    from run import our_version

    tours = {}
    if not args.without_ours:
        VERSIONS["ours"] = our_version(args.ours)
        tours["ours"] = refusals(tour_ours(args.ours, sites))
    for name in filter(None, args.refs.split(",")):
        # Now and then one does not start in time; it is worth another go.
        for _ in range(3):
            try:
                tours[name] = refusals(tour_reference(name, sites))
                break
            except Exception as e:
                print(f"{name}: unavailable ({str(e).splitlines()[0] if str(e) else type(e).__name__})", file=sys.stderr)
    data = {"date": datetime.date.today().isoformat(), "os": platform.system(), "window": [W, H], "versions": VERSIONS, "sites": sites, "browsers": tours}
    Path(args.out).parent.mkdir(parents=True, exist_ok=True)
    Path(args.out).write_text(json.dumps(data, indent=1, ensure_ascii=False), encoding="utf-8")


if __name__ == "__main__":
    main()
