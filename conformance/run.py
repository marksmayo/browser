#!/usr/bin/env python3
"""Run the Acid1, Acid2, Acid3 and HTML5test conformance tests.

Our browser is driven through its command line. Chrome, Firefox and Edge are
driven through Selenium so their scores can be read back for comparison.

* Acid1 / Acid2 are visual tests: the score is the percentage of pixels that
  match Chrome's rendering of the same page at the same viewport size
  (font anti-aliasing differs between engines, so a small tolerance applies).
* Acid3 reports its own score out of 100.
* HTML5test reports its own point total.

Nothing here is hard-coded: a browser that cannot run a test scores 0.
"""
import argparse
import datetime
import json
import os
import re
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from PIL import Image, ImageChops

HERE = Path(__file__).resolve().parent
W, H = 800, 600

TESTS = {
    "acid1": {"url": "https://www.w3.org/Style/CSS/Test/CSS1/current/test5526c.htm", "kind": "visual", "target": "100% match"},
    "acid2": {"url": "http://acid2.acidtests.org/#top", "kind": "visual", "target": "100% match"},
    "acid3": {"url": "http://acid3.acidtests.org/", "kind": "score", "max": 100, "target": "100/100"},
    "html5test": {"url": "https://html5test.com/", "kind": "score", "max": 555, "target": "highest of the four"},
    # Public suites that write their result into the page. "selector" is the element, "regex" pulls the number out.
    "css3test": {"url": "https://css3test.com/", "kind": "suite", "selector": "#score", "regex": r"(\d+)\s*%", "timeout": 120, "target": "percent, higher is better"},
    "octane": {"url": "https://chromium.github.io/octane/?auto=1", "kind": "suite", "selector": "#main-banner", "regex": r"Octane Score:\s*(\d+)", "timeout": 900,
               "target": "higher is better"},
    "speedometer": {"url": "https://browserbench.org/Speedometer3.1/?startAutomatically&iterationCount=3", "kind": "suite", "selector": "#result-number",
                    "regex": r"^\s*(\d+(?:\.\d+)?)\s*$", "timeout": 600, "target": "runs per minute, higher is better"},
    "jetstream": {"url": "https://browserbench.org/JetStream3.0/?startAutomatically=true", "kind": "suite", "selector": "#result-summary .score",
                  "regex": r"^\s*(\d+(?:\.\d+)?)", "timeout": 1500, "target": "higher is better"},
    # "start" is run once the page has loaded, for suites that wait for a click.
    "motionmark": {"url": "https://browserbench.org/MotionMark1.3.2/", "kind": "suite", "selector": "#results .score", "start": "benchmarkController.startBenchmark()",
                   "regex": r"^\s*(\d+(?:\.\d+)?)\s*@", "timeout": 900, "target": "higher is better"},
    # "read" is an expression to evaluate where the text of one element is not enough: this suite counts up as it goes.
    # sendresults=false asks the site not to keep the results.
    "browseraudit": {"url": "https://browseraudit.com/test?sendresults=false&displaymode=summary", "kind": "suite", "selector": "#browseraudit-tally-pass",
                     "read": "/finished/.test(document.querySelector('#notification-bar').textContent) ? document.querySelector('#browseraudit-tally-pass').textContent : ''",
                     "regex": r"^\s*(\d+)\s*$", "timeout": 600, "target": "security tests passed, higher is better"},
    # Mozilla's JavaScript suite goes to a page with the times when it is done, in milliseconds.
    "kraken": {"url": "https://mozilla.github.io/krakenbenchmark.mozilla.org/kraken-1.1/driver.html", "kind": "suite", "selector": "#console",
               "regex": r"(?i)total:\s*(\d+(?:\.\d+)?)\s*ms", "timeout": 2400, "target": "milliseconds, lower is better"},
    "ares6": {"url": "https://browserbench.org/ARES-6/", "kind": "suite", "selector": "#Geomean .value", "start": "document.querySelector('#trigger').click()",
              "read": "/Restart/.test(document.querySelector('#status').textContent) ? document.querySelector('#Geomean .value').textContent : ''",
              "regex": r"^\s*(\d+(?:\.\d+)?)", "timeout": 900, "target": "milliseconds, lower is better"},
    # Servers with good, outdated and broken certificates and ciphers: how many of them the browser treats as it should.
    "badssl": {"url": "https://badssl.com/dashboard/", "kind": "suite", "selector": "#table-wrapper",
               "read": "(function () { var r = [].slice.call(document.querySelectorAll('#table-wrapper tbody tr')); return r.length && r.every(function (t) { return /expected-/.test(t.className); }) ? r.filter(function (t) { return !/expected-no/.test(t.className); }).length + '' : ''; })()",
               "regex": r"^\s*(\d+)\s*$", "timeout": 180, "target": "servers treated as they should be, higher is better"},
    # Web Platform Tests: the number of subtests passed across a fixed set of test files.
    "wpt-webrtc": {"urls": [f"https://wpt.live/webrtc/{t}.html" for t in (
                       "RTCPeerConnection-constructor", "RTCPeerConnection-createDataChannel", "RTCPeerConnection-createOffer",
                       "RTCIceCandidate-constructor", "RTCConfiguration-iceServers", "RTCDataChannel-id")],
                   "kind": "suite", "selector": "#summary", "regex": r"(\d+)\s*Pass", "timeout": 90, "target": "subtests passed, higher is better"},
    "wpt-dom": {"urls": [f"https://wpt.live/dom/{t}.html" for t in (
                    "nodes/Node-appendChild", "nodes/Node-cloneNode", "nodes/Element-classlist", "nodes/Document-createElement",
                    "nodes/ParentNode-querySelector-All", "events/Event-dispatch-order", "ranges/Range-compareBoundaryPoints", "traversal/TreeWalker")],
                "kind": "suite", "selector": "#summary", "regex": r"(\d+)\s*Pass", "timeout": 120, "target": "subtests passed, higher is better"},
    "wpt-css": {"urls": [f"https://wpt.live/css/{t}.html" for t in (
                    "css-flexbox/parsing/flex-computed", "css-flexbox/parsing/flex-shorthand", "css-flexbox/parsing/flex-flow-shorthand",
                    "css-grid/grid-layout-properties", "css-variables/variable-css-wide-keywords", "css-variables/variable-cssText",
                    "css-cascade/layer-basic", "css-cascade/import-conditions", "selectors/child-indexed-pseudo-class", "selectors/dir-selector-querySelector")],
                "kind": "suite", "selector": "#summary", "regex": r"(\d+)\s*Pass", "timeout": 90, "target": "subtests passed, higher is better"},
    "wpt-csp": {"urls": [f"https://wpt.live/content-security-policy/{t}.html" for t in (
                    "script-src/injected-inline-script-blocked.sub", "script-src/script-src-1_1", "script-src/script-src-1_10", "script-src/nonce-enforce-blocked",
                    "script-src/script-src-strict_dynamic_eval", "script-src/script-src-overrides-default-src.sub", "img-src/img-src-none-blocks",
                    "img-src/img-src-4_1.sub", "generic/generic-0_2", "generic/generic-0_10.sub")],
                "kind": "suite", "selector": "#summary", "regex": r"(\d+)\s*Pass", "timeout": 60, "target": "subtests passed, higher is better"},
    "wpt-idb": {"urls": [f"https://wpt.live/IndexedDB/{t}.any.html" for t in (
                    "key_valid", "key_invalid", "keypath", "keygenerator", "idbobjectstore_createIndex", "idbobjectstore_getAll",
                    "idbindex_openCursor", "idbcursor-continuePrimaryKey-exceptions", "transaction-abort-multiple-metadata-revert", "idbfactory_open")],
                "kind": "suite", "selector": "#summary", "regex": r"(\d+)\s*Pass", "timeout": 60, "target": "subtests passed, higher is better"},
    # The official tests of ECMAScript, in a page (see test262.py).
    "es262": {"kind": "test262", "timeout": 3000, "target": "percent of a tenth of test262, higher is better"},
    "esnext": {"kind": "test262", "timeout": 1200, "target": "percent of test262's tests of proposals, higher is better"},
}


def suite_urls(spec):
    return spec.get("urls") or [spec["url"]]


def number(text):
    v = float(text)
    return int(v) if v == int(v) else v


def ours_suite(exe, spec):
    """Sum of the suite's result over its pages, or None if our browser produced no result at all."""
    total = None
    read = spec.get("read") or f"(document.querySelector({json.dumps(spec['selector'])})||{{}}).textContent||''"
    # As in a window: time passes, and every change is laid out and painted. It answers with the
    # result once that has stopped changing.
    code = f"(t=>/{spec['regex'].replace('/', chr(92) + '/')}/.test(t)?t:'')(String({read}))"
    if "start" in spec:
        code = f"(performance.now()>3000&&!window.__begun&&(window.__begun=true,{spec['start']}),{code})"
    for url in suite_urls(spec):
        try:
            out = subprocess.run([exe, f"--eval={code}", f"--wait={spec['timeout']}", f"--window-size={W},{H}", url], timeout=spec["timeout"] + 60, capture_output=True, text=True, encoding="utf-8", errors="replace")
        except Exception as e:
            print(f"ours failed on {url}: {e}", file=sys.stderr)
            continue
        m = re.search(spec["regex"], out.stdout.strip())
        if m:
            total = (total or 0) + number(m.group(1))
    return total


SERVER = []


def test262(name, test, spec, out, start, stop):
    """The share of the tests of ECMAScript that a browser passes; the list of the others goes to a file."""
    if not SERVER:
        from test262 import Server
        SERVER.append(Server())
    got = SERVER[0].go(test, start, stop, spec["timeout"])
    if got is None:
        return None
    (out / f"{test}-{name}-failed.txt").write_text("\n".join(got[1]) + "\n", encoding="utf-8")
    return number(str(got[0]))


def ours_test262(exe, test, spec, out):
    going = []

    def start(url):
        going.append(subprocess.Popen([exe, "--eval=(document.querySelector('#summary').textContent==='finished'?'finished':'')", f"--wait={spec['timeout']}", f"--window-size={W},{H}", url],
                                      stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL))

    def stop():
        going[-1].kill()
        going.pop().wait()

    try:
        return test262("ours", test, spec, out, start, stop)
    except Exception as e:
        print(f"ours failed on {test}: {e}", file=sys.stderr)
        return None


def reference_suite(d, spec):
    total = None
    for url in suite_urls(spec):
        d.get("about:blank")
        d.get(url)
        if "start" in spec:
            time.sleep(3)  # it measures the frame rate first
            d.execute_script(spec["start"])
        last, stable, value = None, 0, None
        end = time.time() + spec["timeout"]
        while time.time() < end:
            time.sleep(1)
            read = f"return {spec['read']}" if "read" in spec else "var e=document.querySelector(arguments[0]); return e ? e.textContent : ''"
            txt = d.execute_script(read, spec["selector"]) or ""
            m = re.search(spec["regex"], txt)
            stable = stable + 1 if m and txt == last else 0
            last = txt
            if m:
                value = number(m.group(1))
            # The number can climb while the suite runs: take it once it has stopped changing.
            if stable >= 4:
                break
        if value is not None:
            total = (total or 0) + value
    return total


def similarity(a_path, b_path, diff_path=None, tolerance=64):
    a = Image.open(a_path).convert("RGB")
    b = Image.open(b_path).convert("RGB")
    if a.size != b.size:
        b = b.crop((0, 0, a.size[0], a.size[1])) if b.size[0] >= a.size[0] and b.size[1] >= a.size[1] else b.resize(a.size)
    diff = ImageChops.difference(a, b).convert("L").point(lambda v: 255 if v > tolerance else 0)
    bad = sum(diff.histogram()[1:])
    if diff_path:
        diff.save(diff_path)
    return 100.0 * (1.0 - bad / (a.size[0] * a.size[1]))


def ours_visual(exe, url, png):
    try:
        subprocess.run([exe, f"--screenshot={png}", f"--window-size={W},{H}", url], timeout=120, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        return os.path.exists(png)
    except Exception as e:
        print(f"ours failed on {url}: {e}", file=sys.stderr)
        return False


def ours_score(exe, name, url, png):
    # Read the score out of the element the test's own script writes it to.
    # Without a JavaScript engine that element never holds a number, so the score is 0.
    selector = "#score" if name == "acid3" else ".pointsPanel strong"
    try:
        out = subprocess.run([exe, f"--query={selector}", f"--screenshot={png}", f"--window-size={W},{H}", url], timeout=180, capture_output=True, text=True, encoding="utf-8", errors="replace")
        text = out.stdout.strip()
    except Exception as e:
        print(f"ours failed on {url}: {e}", file=sys.stderr)
        return 0
    m = re.fullmatch(r"(\d+)", text)
    return int(m.group(1)) if m else 0


# The Acid tests are only served over plain http, which Chromium would otherwise try to upgrade and then block.
CHROMIUM_ARGS = (
    "--headless=new", "--no-sandbox", "--hide-scrollbars", "--disable-gpu", "--force-device-scale-factor=1",
    "--disable-features=HttpsUpgrades,HttpsFirstBalancedModeAutoEnable,HttpsFirstModeV2",
)


if sys.platform == "darwin":
    # The machines the results come from have a GPU, which Safari uses too.
    CHROMIUM_ARGS = tuple(a for a in CHROMIUM_ARGS if a != "--disable-gpu")


def make_driver(name):
    from selenium import webdriver

    if name == "chrome":
        o = webdriver.ChromeOptions()
        for a in CHROMIUM_ARGS:
            o.add_argument(a)
        return webdriver.Chrome(options=o)
    if name == "edge":
        o = webdriver.EdgeOptions()
        for a in CHROMIUM_ARGS:
            o.add_argument(a)
        return webdriver.Edge(options=o)
    if name == "firefox":
        o = webdriver.FirefoxOptions()
        o.add_argument("--headless")
        o.set_preference("layout.css.devPixelsPerPx", "1.0")
        o.set_preference("dom.security.https_first", False)
        o.set_preference("dom.security.https_only_mode", False)
        return webdriver.Firefox(options=o)
    if name == "safari":
        # Only on macOS, once `safaridriver --enable` has been run; it has no headless mode.
        return webdriver.Safari()
    if name == "opera":
        exe = next((p for p in OPERA if Path(p).exists()), None)
        if not exe or not os.environ.get("OPERADRIVER"):
            raise RuntimeError("needs Opera, and OPERADRIVER set to the path of its driver")
        o = webdriver.ChromeOptions()
        o.binary_location = exe
        for a in CHROMIUM_ARGS:
            o.add_argument(a)
        o.add_experimental_option("w3c", True)
        return webdriver.Chrome(service=webdriver.ChromeService(os.environ["OPERADRIVER"]), options=o)
    raise ValueError(name)


OPERA = [
    "/Applications/Opera.app/Contents/MacOS/Opera",
    "/usr/bin/opera",
    os.path.expandvars(r"%ProgramFiles%\Opera\opera.exe"),
    os.path.expandvars(r"%LOCALAPPDATA%\Programs\Opera\opera.exe"),
]


def set_viewport(d):
    d.set_window_size(W, H)
    iw, ih = d.execute_script("return [window.innerWidth, window.innerHeight]")
    d.set_window_size(W + (W - iw), H + (H - ih))


def version_of(d):
    """The version of the browser a driver runs, for example "Chrome 148.0.7778.97"."""
    c = d.capabilities
    opera = re.search(r"OPR/([\d.]+)", d.execute_script("return navigator.userAgent"))
    if opera:
        return f"Opera {opera.group(1)}"
    return f"{LABELS[c['browserName'].lower()]} {c['browserVersion']}"


LABELS = {"chrome": "Chrome", "firefox": "Firefox", "microsoftedge": "Edge", "msedge": "Edge", "safari": "Safari"}


def our_version(exe):
    try:
        return subprocess.run([exe, "--version"], timeout=30, capture_output=True, text=True).stdout.strip() or None
    except Exception:
        return None


def reference(name, out):
    """Run every test in one reference browser. Returns {test: result}."""
    res = {}
    try:
        d = make_driver(name)
    except Exception as e:
        print(f"{name}: unavailable ({str(e).splitlines()[0]})", file=sys.stderr)
        return None
    try:
        set_viewport(d)
        d.set_page_load_timeout(90)
        res["version"] = version_of(d)
        for test, spec in TESTS.items():
            png = str(out / f"{test}-{name}.png")
            try:
                if spec["kind"] == "suite":
                    res[test] = {"score": reference_suite(d, spec)}
                    continue
                if spec["kind"] == "test262":
                    def leave():
                        # A page that hangs does not let go of its tab: then on with a new browser.
                        nonlocal d
                        try:
                            d.set_page_load_timeout(20)
                            d.get("about:blank")
                        except Exception:
                            try:
                                d.quit()
                            except Exception:
                                pass
                            d = make_driver(name)
                        d.set_page_load_timeout(90)
                    res[test] = {"score": test262(name, test, spec, out, lambda url: d.get(url), leave)}
                    continue
                d.get("about:blank")
                d.get(spec["url"])
                if spec["kind"] == "visual":
                    time.sleep(2)
                    d.save_screenshot(png)
                    res[test] = {"png": png}
                elif test == "acid3":
                    score, stable, last = 0, 0, None
                    for _ in range(120):
                        time.sleep(0.5)
                        txt = d.execute_script("var e=document.getElementById('score'); return e ? e.textContent : ''") or ""
                        m = re.search(r"\d+", txt)
                        score = int(m.group(0)) if m else 0
                        stable = stable + 1 if txt == last else 0
                        last = txt
                        if stable >= 8:
                            break
                    d.save_screenshot(png)
                    res[test] = {"score": score, "png": png}
                else:
                    score = 0
                    for _ in range(120):
                        time.sleep(0.5)
                        m = re.search(r"scores?\s*</span>\s*<strong>\s*(\d+)\s*</strong>", d.page_source, re.I) or re.search(
                            r"<strong>\s*(\d+)\s*</strong>\s*(?:<[^>]+>\s*)*out of", d.page_source, re.I
                        )
                        if m:
                            score = int(m.group(1))
                            break
                    d.save_screenshot(png)
                    res[test] = {"score": score, "png": png}
            except Exception as e:
                print(f"{name}/{test}: {str(e).splitlines()[0]}", file=sys.stderr)
                res[test] = {"error": True}
                # A crashed tab takes its session with it: go on with a new one.
                try:
                    d.quit()
                except Exception:
                    pass
                d = make_driver(name)
                set_viewport(d)
                d.set_page_load_timeout(90)
    finally:
        try:
            d.quit()
        except Exception:
            pass
    return res


def main():
    # Swish is never run on the profile of whoever runs this.
    os.environ.setdefault("SWISH_PROFILE", tempfile.mkdtemp(prefix="swish-profile-"))
    ap = argparse.ArgumentParser()
    ap.add_argument("--ours", default=str(HERE.parent / "target" / "release" / ("swish.exe" if os.name == "nt" else "swish")))
    ap.add_argument("--out", default=str(HERE / "results"))
    ap.add_argument("--refs", default="chrome,firefox,edge")
    ap.add_argument("--without-ours", action="store_true", help="only the reference browsers")
    ap.add_argument("--only", default="", help="comma-separated test names to run")
    args = ap.parse_args()
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    if args.without_ours:
        global ours_visual, ours_score, ours_suite, ours_test262, our_version
        ours_visual = ours_score = ours_suite = ours_test262 = our_version = lambda *a: None
    if args.only:
        for name in [t for t in TESTS if t not in args.only.split(",")]:
            del TESTS[name]

    refs = {}
    for name in [r for r in args.refs.split(",") if r]:
        # A reference browser's driver can hang on a busy CI runner: try twice, then go on without it.
        r = None
        for attempt in (1, 2):
            try:
                r = reference(name, out)
                break
            except Exception as e:
                print(f"{name}: attempt {attempt} failed ({str(e).splitlines()[0] or type(e).__name__})", file=sys.stderr)
        if r is not None:
            refs[name] = r

    table = {}
    for test, spec in TESTS.items():
        row = {}
        png = str(out / f"{test}-ours.png")
        if spec["kind"] == "visual":
            ok = ours_visual(args.ours, spec["url"], png)
            base = refs.get("chrome", {}).get(test, {}).get("png") or next((r[test]["png"] for r in refs.values() if r.get(test, {}).get("png")), None)
            if ok and base:
                row["ours"] = round(similarity(png, base, str(out / f"{test}-diff.png")), 2)
            else:
                row["ours"] = None if ok else 0.0
            for name, r in refs.items():
                p = r.get(test, {}).get("png")
                row[name] = round(similarity(p, base), 2) if p and base else None
        elif spec["kind"] in ("suite", "test262"):
            row["ours"] = ours_suite(args.ours, spec) if spec["kind"] == "suite" else ours_test262(args.ours, test, spec, out)
            for name, r in refs.items():
                row[name] = r.get(test, {}).get("score")
        else:
            row["ours"] = ours_score(args.ours, test, spec["url"], png)
            for name, r in refs.items():
                row[name] = r.get(test, {}).get("score")
        table[test] = row

    versions = {"ours": our_version(args.ours), **{name: r.get("version") for name, r in refs.items()}}
    today = datetime.date.today().isoformat()

    names = ["ours"] + list(refs)
    label = {"ours": "**Swish**", "chrome": "Chrome", "firefox": "Firefox", "edge": "Edge", "safari": "Safari", "opera": "Opera"}

    def cell(test, v):
        if v is None:
            return "n/a"
        if TESTS[test]["kind"] == "visual":
            return f"{v:.2f}%"
        if TESTS[test]["kind"] == "test262":
            return f"{v:.2f}%"
        if TESTS[test]["kind"] == "suite":
            return str(v)
        return f"{v}/{TESTS[test]['max']}"

    md = ["## Conformance", "", "| Test | " + " | ".join(label[n] for n in names) + " | Target |", "|---|" + "---:|" * len(names) + "---|"]
    for test, row in table.items():
        md.append(f"| {test} | " + " | ".join(cell(test, row.get(n)) for n in names) + f" | {TESTS[test]['target']} |")
    md += [
        "",
        "Acid1 and Acid2 are scored as the share of pixels matching Chrome's rendering of the same page "
        "(so Chrome is 100% by definition; text anti-aliasing accounts for the last fraction of a percent). "
        "Acid3 and HTML5test report their own scores and need JavaScript. The other rows are public suites "
        "(CSS3 Test, Octane 2.0, Speedometer 3.1, JetStream 3, MotionMark 1.3.2, BrowserAudit), fixed sets of Web Platform Tests, and test262, read from the page; "
        "n/a means the browser produced no result.",
        "",
    ]
    md = "\n".join(md)
    md += "\nVersions tested: " + ", ".join(v for v in versions.values() if v) + ".\n"
    # Kept with each test, as tests can come from different runs.
    for row in table.values():
        row["versions"] = versions
        row["date"] = today
    (out / "conformance.json").write_text(json.dumps(table, indent=2))
    (out / "conformance.md").write_text(md, encoding="utf-8")
    if os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as f:
            f.write(md + "\n")
    print(md)


if __name__ == "__main__":
    main()
