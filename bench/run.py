#!/usr/bin/env python3
"""Benchmark this browser against Chrome, Firefox and Edge.

For every page in the corpus and every browser found on the machine:

* time    - wall-clock time for a cold process to load the page and write a
            screenshot (median of N runs), i.e. launch-to-pixels
* memory  - peak memory of the whole process tree while doing so, sampled
            externally: RSS summed over processes, and USS (memory unique to
            the processes, which does not double count shared pages)
* install - size on disk of the browser installation

Results go to a JSON file and a Markdown report (also appended to
$GITHUB_STEP_SUMMARY when set).
"""
import argparse
import datetime
import json
import os
import platform
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

import psutil

W, H = 1024, 768
HERE = Path(__file__).resolve().parent


def find(names, paths):
    for env in names.get("env", []):
        if os.environ.get(env) and Path(os.environ[env]).exists():
            return os.environ[env]
    for p in paths:
        p = os.path.expandvars(os.path.expanduser(p))
        if Path(p).exists():
            return p
    for n in names.get("which", []):
        w = shutil.which(n)
        if w:
            return w
    return None


def discover(ours):
    b = {}
    if ours and Path(ours).exists():
        b["ours"] = str(Path(ours).resolve())
    chrome = find(
        {"env": ["CHROME_BIN"], "which": ["google-chrome", "google-chrome-stable", "chrome"]},
        [
            r"%ProgramFiles%\Google\Chrome\Application\chrome.exe",
            r"%ProgramFiles(x86)%\Google\Chrome\Application\chrome.exe",
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        ],
    )
    edge = find(
        {"env": ["EDGE_BIN"], "which": ["microsoft-edge", "microsoft-edge-stable", "msedge"]},
        [
            r"%ProgramFiles(x86)%\Microsoft\Edge\Application\msedge.exe",
            r"%ProgramFiles%\Microsoft\Edge\Application\msedge.exe",
            "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
        ],
    )
    firefox = find(
        {"env": ["FIREFOX_BIN"], "which": ["firefox"]},
        [
            r"%ProgramFiles%\Mozilla Firefox\firefox.exe",
            r"%ProgramFiles(x86)%\Mozilla Firefox\firefox.exe",
            "/Applications/Firefox.app/Contents/MacOS/firefox",
        ],
    )
    opera = find(
        {"env": ["OPERA_BIN"], "which": ["opera", "opera-stable"]},
        [
            r"%ProgramFiles%\Opera\opera.exe",
            r"%LOCALAPPDATA%\Programs\Opera\opera.exe",
            "/Applications/Opera.app/Contents/MacOS/Opera",
        ],
    )
    if opera:
        b["opera"] = opera
    if chrome:
        b["chrome"] = chrome
    if firefox:
        b["firefox"] = firefox
    if edge:
        b["edge"] = edge
    return b


def command(name, exe, url, png, profile, hold_ms=0):
    if name == "ours":
        cmd = [exe, f"--screenshot={png}", f"--window-size={W},{H}"]
        if hold_ms:
            cmd.append(f"--hold-ms={hold_ms}")
        return cmd + [url]
    if name in ("chrome", "edge"):
        return [
            exe, "--headless=new", "--disable-gpu", "--no-sandbox", "--hide-scrollbars", "--no-first-run",
            "--no-default-browser-check", "--disable-extensions", "--disable-background-networking",
            "--disable-component-update", "--disable-sync", f"--user-data-dir={profile}",
            f"--screenshot={png}", f"--window-size={W},{H}", url,
        ]
    if name == "firefox":
        return [exe, "--headless", "--no-remote", "--profile", profile, "--screenshot", png, f"--window-size={W},{H}", url]
    raise ValueError(name)


def tree(proc):
    try:
        return [proc] + proc.children(recursive=True)
    except psutil.Error:
        return []


def sample(proc, cpu):
    """Memory of the process tree now, how many processes it has, and (into `cpu`) the CPU time each has used."""
    rss = uss = count = 0
    for p in tree(proc):
        try:
            rss += p.memory_info().rss
            count += 1
            t = p.cpu_times()
            cpu[p.pid] = max(cpu.get(p.pid, 0.0), t.user + t.system)
            try:
                uss += p.memory_full_info().uss
            except (psutil.AccessDenied, AttributeError):
                pass
        except psutil.Error:
            pass
    return rss, uss, count


def kill(proc):
    for p in reversed(tree(proc)):
        try:
            p.kill()
        except psutil.Error:
            pass


def run_once(name, exe, url, workdir, measure_memory, timeout=120):
    png = str(Path(workdir) / "shot.png")
    if os.path.exists(png):
        os.remove(png)
    profile = tempfile.mkdtemp(prefix=f"prof-{name}-", dir=workdir)
    cmd = command(name, exe, url, png, profile, hold_ms=400 if measure_memory else 0)
    env = dict(os.environ, MOZ_HEADLESS="1")
    t0 = time.perf_counter()
    proc = psutil.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, env=env)
    peak_rss = peak_uss = peak_procs = 0
    cpu = {}
    ok = True
    while True:
        if measure_memory:
            rss, uss, count = sample(proc, cpu)
            peak_rss, peak_uss, peak_procs = max(peak_rss, rss), max(peak_uss, uss), max(peak_procs, count)
        try:
            proc.wait(timeout=0.005 if measure_memory else 0.002)
            break
        except psutil.TimeoutExpired:
            if time.perf_counter() - t0 > timeout:
                kill(proc)
                ok = False
                break
    elapsed = time.perf_counter() - t0
    # Some browsers leave helper processes behind; make sure the tree is gone.
    kill(proc)
    ok = ok and os.path.exists(png) and os.path.getsize(png) > 0
    # What the browser left on disk for a brand-new profile.
    disk = dir_size(profile)
    shutil.rmtree(profile, ignore_errors=True)
    return {"ok": ok, "ms": elapsed * 1000.0, "rss": peak_rss, "uss": peak_uss, "procs": peak_procs, "cpu_ms": sum(cpu.values()) * 1000.0, "disk": disk}


def dir_size(path):
    total = 0
    for root, _dirs, files in os.walk(path):
        for f in files:
            fp = os.path.join(root, f)
            try:
                if not os.path.islink(fp):
                    total += os.path.getsize(fp)
            except OSError:
                pass
    return total


def install_size(name, exe):
    real = Path(os.path.realpath(exe))
    if name == "ours":
        return real.stat().st_size, str(real)
    # A launcher script (Linux) points at the real install directory.
    if real.stat().st_size < 64 * 1024:
        try:
            text = real.read_text(errors="ignore")
            for cand in ("/opt/google/chrome", "/opt/microsoft/msedge", "/usr/lib/firefox", "/usr/lib64/firefox", "/snap/firefox/current"):
                if cand in text and Path(cand).is_dir():
                    return dir_size(cand), cand
        except OSError:
            pass
    for parent in real.parents:
        if parent.suffix == ".app":
            return dir_size(parent), str(parent)
    return dir_size(real.parent), str(real.parent)


def version(name, exe):
    if platform.system() == "Windows" and name != "ours":
        try:
            out = subprocess.run(
                ["powershell", "-NoProfile", "-Command", f"(Get-Item '{exe}').VersionInfo.ProductVersion"],
                capture_output=True, text=True, timeout=30,
            )
            return out.stdout.strip()
        except Exception:
            return "?"
    try:
        out = subprocess.run([exe, "--version"], capture_output=True, text=True, timeout=30)
        return (out.stdout or out.stderr).strip().splitlines()[0]
    except Exception:
        return "?"


def engine_timing(exe, url, workdir):
    png = str(Path(workdir) / "t.png")
    try:
        out = subprocess.run([exe, f"--screenshot={png}", f"--window-size={W},{H}", "--timing", url], capture_output=True, text=True, timeout=60)
        return json.loads(out.stderr.strip().splitlines()[-1])
    except Exception:
        return None


LABEL = {"ours": "**browser** (ours)", "chrome": "Chrome", "firefox": "Firefox", "edge": "Edge", "opera": "Opera"}


def mb(n):
    return f"{n / 1048576:.1f}"


def report(res):
    order = [b for b in ("ours", "chrome", "firefox", "edge", "opera") if b in res["browsers"]]
    out = [f"## Benchmark: {res['os']}", ""]
    out.append("| Browser | Version | Install size |")
    out.append("|---|---|---:|")
    for b in order:
        info = res["browsers"][b]
        out.append(f"| {LABEL[b]} | {info['version']} | {mb(info['install_bytes'])} MB |")
    order = [b for b in order if b != "opera"]
    out += ["", f"### Launch to pixels (median of {res['runs']} cold runs, ms, lower is better)", ""]
    out.append("| Page | " + " | ".join(LABEL[b] for b in order) + " | Fastest |")
    out.append("|---|" + "---:|" * len(order) + "---|")
    for page, per in res["pages"].items():
        cells, best = [], None
        for b in order:
            r = per.get(b)
            if not r or not r["ok"]:
                cells.append("failed")
                continue
            cells.append(f"{r['median_ms']:.0f}")
            if best is None or r["median_ms"] < per[best]["median_ms"]:
                best = b
        note = ""
        if best:
            others = [per[b]["median_ms"] for b in order if b != best and per.get(b, {}).get("ok")]
            if others:
                note = f"{LABEL[best]} ({min(others) / per[best]['median_ms']:.1f}x vs next)"
        out.append(f"| {page} | " + " | ".join(cells) + f" | {note} |")
    for key, title in (("uss", "Peak memory unique to the browser (USS, MB)"), ("rss", "Peak memory summed over processes (RSS, MB)")):
        out += ["", f"### {title}, lower is better", ""]
        out.append("| Page | " + " | ".join(LABEL[b] for b in order) + " |")
        out.append("|---|" + "---:|" * len(order))
        for page, per in res["pages"].items():
            cells = []
            for b in order:
                r = per.get(b)
                cells.append(mb(r[key]) if r and r["ok"] and r[key] else "n/a")
            out.append(f"| {page} | " + " | ".join(cells) + " |")
    if res.get("engine"):
        out += ["", "### Our engine, per phase (ms)", "", "| Page | DOM nodes | Parse | Style | Layout | Paint | PNG encode | Total |", "|---|---:|---:|---:|---:|---:|---:|---:|"]
        for page, t in res["engine"].items():
            if t:
                out.append(
                    f"| {page} | {t['nodes']} | {t['parse_ms']:.1f} | {t['style_ms']:.1f} | {t['layout_ms']:.1f} | {t['paint_ms']:.1f} | {t['encode_ms']:.1f} | {t['total_ms']:.1f} |"
                )
    out += [
        "",
        "Notes: every run is a fresh process with a fresh profile, headless, writing a 1024x768 PNG. "
        "RSS double counts memory shared between a browser's processes; USS does not. "
        "Chrome, Firefox and Edge are complete browsers with JIT-compiling JavaScript engines, GPU compositors and sandboxes "
        "that this engine does not have yet, so they do far more work at start-up.",
        "",
    ]
    return "\n".join(out)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--ours", default=str(HERE.parent / "target" / "release" / ("browser.exe" if os.name == "nt" else "browser")))
    ap.add_argument("--pages", default=str(HERE / "pages"))
    ap.add_argument("--out", default=str(HERE / "results"))
    ap.add_argument("--runs", type=int, default=7)
    ap.add_argument("--mem-runs", type=int, default=3)
    ap.add_argument("--only", default="", help="comma-separated browser names to include")
    args = ap.parse_args()

    browsers = discover(args.ours)
    if args.only:
        browsers = {k: v for k, v in browsers.items() if k in args.only.split(",")}
    if "ours" not in browsers:
        print(f"our binary not found at {args.ours}; build it with `cargo build --release`", file=sys.stderr)
    pages = sorted(Path(args.pages).glob("*.html"), key=lambda p: (p.stem != "blank", p.stat().st_size))
    if not pages:
        sys.exit("no pages; run bench/gen_pages.py first")
    Path(args.out).mkdir(parents=True, exist_ok=True)

    res = {"date": datetime.date.today().isoformat(), "os": f"{platform.system()} {platform.release()} ({platform.machine()})", "runs": args.runs, "browsers": {}, "pages": {}, "engine": {}}
    for name, exe in browsers.items():
        size, where = install_size(name, exe)
        res["browsers"][name] = {"path": exe, "version": version(name, exe), "install_bytes": size, "install_path": where}
        print(f"{name}: {exe}  ({mb(size)} MB at {where})", flush=True)

    # Opera does not write a screenshot when asked to on the command line, so only its size is known.
    browsers.pop("opera", None)

    with tempfile.TemporaryDirectory(prefix="bench-") as work:
        for name, exe in browsers.items():
            # Warm the OS file cache so the first measured run is not penalised.
            run_once(name, exe, pages[0].as_uri(), work, False)
        for page in pages:
            url = page.as_uri()
            res["pages"][page.stem] = {}
            for name, exe in browsers.items():
                times, ok = [], True
                for _ in range(args.runs):
                    r = run_once(name, exe, url, work, False)
                    ok = ok and r["ok"]
                    times.append(r["ms"])
                rss = uss = procs = disk = 0
                cpu = []
                for _ in range(args.mem_runs):
                    r = run_once(name, exe, url, work, True)
                    ok = ok and r["ok"]
                    rss, uss, procs, disk = max(rss, r["rss"]), max(uss, r["uss"]), max(procs, r["procs"]), max(disk, r["disk"])
                    cpu.append(r["cpu_ms"])
                entry = {"ok": ok, "median_ms": statistics.median(times), "min_ms": min(times), "max_ms": max(times), "rss": rss, "uss": uss,
                         "procs": procs, "cpu_ms": statistics.median(cpu) if cpu else 0, "disk": disk}
                res["pages"][page.stem][name] = entry
                print(f"{page.stem:10} {name:8} {entry['median_ms']:8.1f} ms  rss {mb(rss):>7} MB  uss {mb(uss):>7} MB  {'ok' if ok else 'FAILED'}", flush=True)
            if "ours" in browsers:
                res["engine"][page.stem] = engine_timing(browsers["ours"], url, work)

    tag = platform.system().lower()
    (Path(args.out) / f"bench-{tag}.json").write_text(json.dumps(res, indent=2))
    md = report(res)
    (Path(args.out) / f"bench-{tag}.md").write_text(md, encoding="utf-8")
    if os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as f:
            f.write(md + "\n")
    print("\n" + md)
    if "ours" in browsers and not all(p["ours"]["ok"] for p in res["pages"].values()):
        sys.exit("our browser failed to render at least one page")


if __name__ == "__main__":
    main()
