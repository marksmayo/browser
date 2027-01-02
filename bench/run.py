#!/usr/bin/env python3
"""Benchmark this browser against Chrome, Firefox and Edge.

For every page in the corpus and every browser found on the machine:

* time    - wall-clock time for a cold process to load the page and write a
            screenshot (median of N runs), i.e. launch-to-pixels
* memory  - peak memory of the whole process tree while doing so, sampled
            externally: RSS summed over processes, and USS (memory unique to
            the processes, which does not double count shared pages)
* install - size on disk of the browser installation
* startup - wall-clock time from launching the browser as its user does, with
            its window, to that window being on the screen (median of N runs)

Opera and Safari write no screenshot when asked to on the command line, so they
are steered through WebDriver: launched by their driver, sent to the page and
asked for a picture of it. Their times include the driver's own start, and are
marked as measured another way ("driven").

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
import threading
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
    safari = "/Applications/Safari.app/Contents/MacOS/Safari"
    if platform.system() == "Darwin" and Path(safari).exists() and shutil.which("safaridriver"):
        b["safari"] = safari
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
    return sample_all(tree(proc), cpu)


def sample_all(procs, cpu):
    rss = uss = count = 0
    for p in procs:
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


# Start-up: from launching the browser as its user does to its window being on the screen.

# A window smaller than this is not a browser's: a tooltip, a splash, a helper.
SMALLEST = (400, 300)
SYSTEM = platform.system()


def windows_now(env):
    """The windows on the screen that are large enough to be a browser's: what each is known by, and whose it is (None if that cannot be told)."""
    out = {}
    if SYSTEM == "Windows":
        import ctypes
        from ctypes import wintypes
        user, dwm = ctypes.windll.user32, ctypes.windll.dwmapi

        def each(hwnd, _):
            r, hidden, pid = wintypes.RECT(), ctypes.c_int(0), wintypes.DWORD(0)
            if user.IsWindowVisible(hwnd) and user.GetWindowRect(hwnd, ctypes.byref(r)) and r.right - r.left >= SMALLEST[0] and r.bottom - r.top >= SMALLEST[1]:
                # A window that is kept from the screen counts as shown to the calls above.
                dwm.DwmGetWindowAttribute(hwnd, 14, ctypes.byref(hidden), ctypes.sizeof(hidden))
                if not hidden.value:
                    user.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
                    out[hwnd] = pid.value
            return True
        user.EnumWindows(ctypes.WINFUNCTYPE(ctypes.c_bool, wintypes.HWND, wintypes.LPARAM)(each), 0)
    elif SYSTEM == "Darwin":
        import Quartz
        for w in Quartz.CGWindowListCopyWindowInfo(Quartz.kCGWindowListOptionOnScreenOnly, Quartz.kCGNullWindowID) or []:
            b = w.get("kCGWindowBounds") or {}
            if w.get("kCGWindowLayer") == 0 and b.get("Width", 0) >= SMALLEST[0] and b.get("Height", 0) >= SMALLEST[1]:
                out[w["kCGWindowNumber"]] = w.get("kCGWindowOwnerPID")
    else:
        ask = lambda *a: subprocess.run(["xdotool", *a], capture_output=True, text=True, env=env, timeout=10).stdout
        for wid in ask("search", "--onlyvisible", "--name", "").split():
            size = dict(line.split("=", 1) for line in ask("getwindowgeometry", "--shell", wid).splitlines() if "=" in line)
            if int(size.get("WIDTH", 0)) >= SMALLEST[0] and int(size.get("HEIGHT", 0)) >= SMALLEST[1]:
                pid = ask("getwindowpid", wid).strip()
                out[wid] = int(pid) if pid.isdigit() else None
    return out


def screen():
    """What it takes to see windows come up: the environment to start browsers in and a display to stop afterwards, or None if they cannot be seen here."""
    env = dict(os.environ)
    if SYSTEM == "Windows":
        return env, None
    if SYSTEM == "Darwin":
        try:
            import Quartz  # noqa: F401
        except ImportError:
            return None
        return env, None
    if not shutil.which("xdotool"):
        return None
    if env.get("DISPLAY"):
        return env, None
    if not shutil.which("Xvfb"):
        return None
    # A machine without a screen is given one.
    env["DISPLAY"] = ":97"
    env.pop("WAYLAND_DISPLAY", None)
    return env, lit()


def lit():
    """A screen of the machine's own making."""
    display = subprocess.Popen(["Xvfb", ":97", "-screen", "0", "1600x1200x24", "-nolisten", "tcp"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    time.sleep(1.0)
    return display


def window_command(name, exe, profile):
    if name == "ours":
        return [exe, "about:blank"]
    if name == "firefox":
        return [exe, "--no-remote", "--profile", profile, "about:blank"]
    if name == "safari":
        return [exe]
    cmd = [exe, "--no-first-run", "--no-default-browser-check", "--disable-sync", "--disable-component-update", f"--user-data-dir={profile}", "about:blank"]
    return cmd + ["--no-sandbox"] if SYSTEM == "Linux" else cmd


def is_of(pid, proc, exe, since):
    """Is a window's process the browser that was started? A browser may hand over to another process of its own,
    which is then one of the same name that began after the launch: never a browser that was already open."""
    if pid is None:
        return True
    if any(p.pid == pid for p in tree(proc)):
        return True
    try:
        p = psutil.Process(pid)
        return p.create_time() >= since and p.name().lower().split(".")[0] == Path(exe).name.lower().split(".")[0]
    except psutil.Error:
        return False


def gone(proc):
    try:
        return not proc.is_running() or proc.status() == psutil.STATUS_ZOMBIE
    except psutil.Error:
        return True


def start_once(name, exe, workdir, env, timeout=60):
    """Milliseconds from launching a browser to its window being on the screen, or None if none came."""
    profile = tempfile.mkdtemp(prefix=f"prof-{name}-", dir=workdir)
    before = set(windows_now(env))
    since = time.time() - 0.5
    t0 = time.perf_counter()
    said = open(Path(workdir) / f"said-{name}.txt", "w+b")
    proc = psutil.Popen(window_command(name, exe, profile), stdout=subprocess.DEVNULL, stderr=said, env=dict(env, SWISH_PROFILE=profile))
    took, owners = None, set()
    while time.perf_counter() - t0 < timeout:
        if gone(proc):
            # It may have handed over to another process of its own: that one is given a little while.
            timeout = min(timeout, time.perf_counter() - t0 + 5)
        mine = [pid for w, pid in windows_now(env).items() if w not in before and is_of(pid, proc, exe, since)]
        if mine:
            took = (time.perf_counter() - t0) * 1000.0
            owners = {pid for pid in mine if pid}
            break
        time.sleep(0.002)
    if took is None:
        # Why no window came is worth knowing.
        said.seek(0)
        last = said.read().decode("utf-8", "replace").strip().splitlines()[-6:]
        print(f"startup {name}: no window; it said: " + (" | ".join(s[:200] for s in last) or "nothing"), file=sys.stderr, flush=True)
    said.close()
    kill(proc)
    for pid in owners:
        try:
            kill(psutil.Process(pid))
        except psutil.Error:
            pass
    time.sleep(0.5)
    shutil.rmtree(profile, ignore_errors=True)
    return took


def startup(browsers, workdir, runs):
    """How long each browser takes to put its window on the screen."""
    seen = screen()
    if not seen:
        print("startup: no way to see windows here, so it is not timed", flush=True)
        return {}
    env, display = seen
    out = {}
    try:
        for name, exe in browsers.items():
            try:
                if display and display.poll() is not None:
                    # The screen went away with the browser before: another is put up.
                    print("startup: the screen was gone and is put up again", flush=True)
                    display = lit()
                # Once to warm the file cache, as for the pages; and once more if no window came, which a
                # browser's first run on a machine may be too slow or too busy for.
                first = start_once(name, exe, workdir, env)
                if first is None:
                    if display and display.poll() is not None:
                        display = lit()
                    first = start_once(name, exe, workdir, env)
                # One that shows no window the first time is not waited for again and again.
                times = [start_once(name, exe, workdir, env) for _ in range(runs)] if first is not None else []
            except Exception as e:
                print(f"startup {name}: {e}", file=sys.stderr, flush=True)
                continue
            if times and all(t is not None for t in times):
                out[name] = {"ok": True, "median_ms": statistics.median(times), "min_ms": min(times), "max_ms": max(times)}
                print(f"startup    {name:8} {out[name]['median_ms']:8.1f} ms", flush=True)
            else:
                print(f"startup    {name:8} no window came", flush=True)
    finally:
        if display:
            display.kill()
    return out


# The browsers that are steered through WebDriver.
DRIVEN = ("opera", "safari")


def can_drive(name):
    """Is there what it takes to steer this browser?"""
    try:
        import selenium  # noqa: F401
    except ImportError:
        return False
    return name == "safari" or bool(os.environ.get("OPERADRIVER") and Path(os.environ["OPERADRIVER"]).exists())


def start_driven(name, exe, profile):
    from selenium import webdriver
    if name == "safari":
        return webdriver.Safari()
    o = webdriver.ChromeOptions()
    o.binary_location = exe
    args = ["--headless=new", "--no-sandbox", "--hide-scrollbars", "--no-first-run", "--no-default-browser-check", "--disable-extensions",
            "--disable-background-networking", "--disable-component-update", "--disable-sync", f"--user-data-dir={profile}", f"--window-size={W},{H}"]
    if platform.system() != "Darwin":
        args.append("--disable-gpu")
    for a in args:
        o.add_argument(a)
    # Opera's driver takes no session without being told which protocol is spoken.
    o.add_experimental_option("w3c", True)
    return webdriver.Chrome(service=webdriver.ChromeService(os.environ["OPERADRIVER"]), options=o)


def driven_procs(name, driver):
    """The browser's own processes, without the driver that steers it."""
    try:
        if name == "safari":
            # Safari is started by the system, not as a child of its driver.
            return [p for p in psutil.process_iter(["name"]) if (p.info["name"] or "") == "Safari" or (p.info["name"] or "").startswith("com.apple.WebKit")]
        return psutil.Process(driver.service.process.pid).children(recursive=True)
    except (psutil.Error, AttributeError):
        return []


def run_driven(name, exe, url, workdir, measure_memory, timeout=120):
    png = str(Path(workdir) / "shot.png")
    if os.path.exists(png):
        os.remove(png)
    profile = tempfile.mkdtemp(prefix=f"prof-{name}-", dir=workdir)
    peak = [0, 0, 0]
    cpu = {}
    stop = threading.Event()
    driver = None
    ok = True

    def watch():
        while not stop.is_set():
            rss, uss, count = sample_all(driven_procs(name, driver), cpu)
            peak[0], peak[1], peak[2] = max(peak[0], rss), max(peak[1], uss), max(peak[2], count)
            stop.wait(0.005)

    t0 = time.perf_counter()
    try:
        driver = start_driven(name, exe, profile)
        watcher = threading.Thread(target=watch, daemon=True) if measure_memory else None
        if watcher:
            watcher.start()
        driver.set_page_load_timeout(timeout)
        if name == "safari":
            driver.set_window_size(W, H)
        driver.get(url)
        ok = bool(driver.save_screenshot(png))
        elapsed = time.perf_counter() - t0
        if watcher:
            # As long as the others are held to be measured.
            time.sleep(0.4)
    except Exception as e:  # a driver that does not fit its browser, a page that does not load
        print(f"{name}: {str(e).splitlines()[0] if str(e) else type(e).__name__}", file=sys.stderr, flush=True)
        ok, elapsed = False, time.perf_counter() - t0
    finally:
        stop.set()
        left = driven_procs(name, driver) if driver and name != "safari" else []
        try:
            if driver:
                driver.quit()
        except Exception:
            pass
        for p in left:
            try:
                p.kill()
            except psutil.Error:
                pass
    ok = ok and os.path.exists(png) and os.path.getsize(png) > 0
    disk = dir_size(profile)
    shutil.rmtree(profile, ignore_errors=True)
    return {"ok": ok, "ms": elapsed * 1000.0, "rss": peak[0], "uss": peak[1], "procs": peak[2], "cpu_ms": sum(cpu.values()) * 1000.0, "disk": disk}


def run_once(name, exe, url, workdir, measure_memory, timeout=120):
    if name in DRIVEN:
        return run_driven(name, exe, url, workdir, measure_memory, timeout)
    png = str(Path(workdir) / "shot.png")
    if os.path.exists(png):
        os.remove(png)
    profile = tempfile.mkdtemp(prefix=f"prof-{name}-", dir=workdir)
    cmd = command(name, exe, url, png, profile, hold_ms=400 if measure_memory else 0)
    env = dict(os.environ, MOZ_HEADLESS="1", SWISH_PROFILE=profile)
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
    if name == "safari":
        # Its engine is part of the system, so its size cannot be told apart.
        return 0, "part of macOS"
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
    if name == "safari":
        # Asking the program itself would open it.
        try:
            out = subprocess.run(["defaults", "read", "/Applications/Safari.app/Contents/Info", "CFBundleShortVersionString"], capture_output=True, text=True, timeout=30)
            return out.stdout.strip() or "?"
        except Exception:
            return "?"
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


LABEL = {"ours": "**Swish**", "chrome": "Chrome", "firefox": "Firefox", "edge": "Edge", "opera": "Opera", "safari": "Safari"}


def mb(n):
    return f"{n / 1048576:.1f}"


def report(res):
    order = [b for b in ("ours", "chrome", "firefox", "edge", "opera", "safari") if b in res["browsers"]]
    out = [f"## Benchmark: {res['os']}", ""]
    out.append("| Browser | Version | Install size |")
    out.append("|---|---|---:|")
    for b in order:
        info = res["browsers"][b]
        out.append(f"| {LABEL[b]} | {info['version']} | {mb(info['install_bytes'])} MB |")
    # Only those that were timed: a browser that could not be steered has its size alone.
    order = [b for b in order if any(b in per for per in res["pages"].values())]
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
    if res.get("startup"):
        shown = [b for b in ("ours", "chrome", "firefox", "edge", "opera", "safari") if b in res["startup"]]
        out += ["", f"### Start-up: launch to a window on the screen (median of {res['runs']} runs, ms, lower is better)", ""]
        out.append("| " + " | ".join(LABEL[b] for b in shown) + " |")
        out.append("|" + "---:|" * len(shown))
        out.append("| " + " | ".join(f"{res['startup'][b]['median_ms']:.0f}" for b in shown) + " |")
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
        "Opera and Safari are steered through WebDriver, as they write no picture when asked to on the command line: their times include the driver's start. "
        "RSS double counts memory shared between a browser's processes; USS does not. "
        "Chrome, Firefox and Edge are complete browsers with JIT-compiling JavaScript engines, GPU compositors and sandboxes "
        "that this engine does not have yet, so they do far more work at start-up.",
        "",
    ]
    return "\n".join(out)


def main():
    # Swish is never run on the profile of whoever runs this.
    os.environ.setdefault("SWISH_PROFILE", tempfile.mkdtemp(prefix="swish-profile-"))
    ap = argparse.ArgumentParser()
    ap.add_argument("--ours", default=str(HERE.parent / "target" / "release" / ("swish.exe" if os.name == "nt" else "swish")))
    ap.add_argument("--pages", default=str(HERE / "pages"))
    ap.add_argument("--out", default=str(HERE / "results"))
    ap.add_argument("--runs", type=int, default=7)
    ap.add_argument("--mem-runs", type=int, default=3)
    ap.add_argument("--only", default="", help="comma-separated browser names to include")
    ap.add_argument("--no-startup", action="store_true", help="do not open the browsers' windows to time their start-up")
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

    if not args.no_startup:
        with tempfile.TemporaryDirectory(prefix="bench-", ignore_cleanup_errors=True) as work:
            res["startup"] = startup(browsers, work, args.runs)

    # Opera and Safari write no screenshot when asked to on the command line: they are steered, where
    # there is a driver for them, and otherwise only their size is known.
    for name in DRIVEN:
        if name in browsers and not can_drive(name):
            print(f"{name}: no driver to steer it with, so it is not timed", flush=True)
            browsers.pop(name)

    with tempfile.TemporaryDirectory(prefix="bench-", ignore_cleanup_errors=True) as work:
        for name, exe in list(browsers.items()):
            # Warm the OS file cache so the first measured run is not penalised.
            warm = run_once(name, exe, pages[0].as_uri(), work, False)
            if name in DRIVEN and not warm["ok"]:
                print(f"{name}: could not be steered, so it is not timed", flush=True)
                browsers.pop(name)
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
                if name in DRIVEN:
                    entry["driven"] = True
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
