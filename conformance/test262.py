"""test262, the official tests of ECMA-262, for a browser to run in a page (test262.html).

The tests come from https://github.com/tc39/test262 at a fixed commit, and this serves them on a port of
this machine, to which only this machine can connect. What is tested with them:

* `es262`: the language as standardised. One test in ten, always the same ones, as all of them
  would take hours in six browsers.
* `esnext`: every test of the proposals that are all but finished (stage 3), which `features.txt`
  there lists. None of these is in the standard, so no browser has to have them yet.

Left out are the tests of ECMA-402 (`Intl`), those that need several threads that wait for each other,
which the thread of a page may not do, and those that need the garbage collector run at will.
The score is the share of the tests passed, in per cent. A test that hangs the browser has failed.
"""
import http.server
import json
import re
import subprocess
import tempfile
import threading
import time
import urllib.parse
import zlib
from pathlib import Path

HERE = Path(__file__).resolve().parent
COMMIT = "3bdf15a6e251c469fea90cc613486b84272785a7"
ONE_IN = 10
BATCH = 40
# Seconds without news after which the browser is taken to hang.
QUIET = 40


def files():
    """Every file of the tests, by its path. They are read out of git's own store: there are some 50,000,
    which as files would take longer to write and read than the tests take to run."""
    store = Path(tempfile.gettempdir()) / f"test262-{COMMIT[:12]}.git"
    git = lambda *a, **k: subprocess.run(["git", "-C", str(store), *a], check=True, timeout=1200, capture_output=True, **k).stdout
    if not (store / "ready").exists():
        store.mkdir(parents=True, exist_ok=True)
        git("init", "-q", "--bare")
        git("fetch", "-q", "--depth", "1", "https://github.com/tc39/test262", COMMIT)
        (store / "ready").write_text("")
    wanted = {}
    for line in git("ls-tree", "-r", COMMIT).decode("utf-8").splitlines():
        about, path = line.split("\t", 1)
        if path == "features.txt" or path.startswith(("harness/", "test/language/", "test/built-ins/", "test/annexB/")):
            wanted[path] = about.split()[2]
    data = git("cat-file", "--batch", input="\n".join(wanted.values()).encode())
    out, at = {}, 0
    for path in wanted:
        line = data.index(b"\n", at)
        size = int(data[at:line].split()[2])
        out[path] = data[line + 1:line + 1 + size]
        at = line + size + 2
    return out


def listed(head, key):
    """A list in the description of a test: `key: [a, b]`, over several lines or not, or one item to a line."""
    m = re.search(rf"^{key}:\s*\[(.*?)\]", head, re.M | re.S)
    if m:
        return [x.strip() for x in m[1].split(",") if x.strip()]
    m = re.search(rf"^{key}:[ \t]*\r?\n((?:\s+-\s*.*(?:\r?\n|$))+)", head, re.M)
    return [x.strip()[1:].strip() for x in m[1].splitlines() if x.strip()] if m else []


def read(path, code):
    """What the page needs to know of a test, or None if it cannot be run in one."""
    code = code.decode("utf-8")
    m = re.search(r"/\*---(.*?)---\*/", code, re.S)
    if not m:
        return None
    flags, features = listed(m[1], "flags"), listed(m[1], "features")
    if "CanBlockIsTrue" in flags or "host-gc-required" in features or "$262.agent" in code or "$262.gc" in code:
        return None
    negative = re.search(r"^negative:.*?^\s+type:\s*(\w+)", m[1], re.M | re.S)
    raw, module = "raw" in flags, "module" in flags
    modes = [False] if raw or module or "noStrict" in flags else [True] if "onlyStrict" in flags else [False, True]
    return {"path": path, "code": "" if module else code, "features": features, "includes": listed(m[1], "includes"), "negative": negative and negative[1],
            "async": "async" in flags, "raw": raw, "module": module, "modes": modes}


class Tests:
    def __init__(self):
        self.files = files()
        text = self.files["features.txt"].decode("utf-8")
        proposals = text.split("## Standard language features")[0]
        assert proposals != text, "features.txt has changed"
        self.proposed = {x for x in (l.split("#")[0].strip() for l in proposals.splitlines()) if x and not x.startswith("Intl")}
        self.harness = {p[8:]: b.decode("utf-8") for p, b in self.files.items() if p.startswith("harness/") and p.endswith(".js")}
        self.sets = {"es262": [], "esnext": []}
        for path in sorted(self.files):
            if not path.startswith("test/") or not path.endswith(".js") or "_FIXTURE" in path:
                continue
            t = read(path, self.files[path])
            if not t or any(x.startswith("Intl") for x in t["features"]):
                continue
            if self.proposed & set(t["features"]):
                self.sets["esnext"].append(t)
            elif zlib.crc32(path.encode()) % ONE_IN == 0:
                self.sets["es262"].append(t)


class Run:
    """One browser going through one set."""

    def __init__(self, tests):
        self.left = list(tests)
        self.total = len(tests)
        self.out = []
        self.went = {}
        self.suspects = []
        self.heard = time.time()

    def next(self):
        self.heard = time.time()
        if len(self.out) == 1:
            # The page went under with this one alone.
            self.went[self.out[0]["path"]] = False
        elif self.out:
            self.suspects += self.out
        if self.suspects:
            self.out = [self.suspects.pop(0)]
        else:
            self.out, self.left = self.left[:BATCH], self.left[BATCH:]
        return self.out

    def done(self, went):
        self.heard = time.time()
        self.went.update(went)
        self.out = []

    def over(self):
        return len(self.went) >= self.total

    def score(self):
        return round(100 * sum(self.went.values()) / self.total, 2) if self.total else None


class Server:
    def __init__(self):
        self.tests = tests = Tests()
        self.runs = runs = {}

        class Handler(http.server.BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def log_message(self, *a):
                pass

            def answer(self, body, kind="application/json", status=200):
                body = body if isinstance(body, bytes) else body.encode("utf-8")
                self.send_response(status)
                self.send_header("Content-Type", kind)
                self.send_header("Content-Length", str(len(body)))
                self.send_header("Cache-Control", "no-store")
                # Memory that threads share is there only for pages that keep themselves to themselves.
                self.send_header("Cross-Origin-Opener-Policy", "same-origin")
                self.send_header("Cross-Origin-Embedder-Policy", "require-corp")
                self.end_headers()
                self.wfile.write(body)

            def do_GET(self):
                at = urllib.parse.urlsplit(self.path)
                if at.path == "/":
                    return self.answer((HERE / "test262.html").read_bytes(), "text/html; charset=utf-8")
                if at.path == "/harness":
                    return self.answer(json.dumps(tests.harness))
                if at.path == "/next" and at.query in runs:
                    return self.answer(json.dumps(runs[at.query].next()))
                if at.path.startswith("/t/"):
                    path = urllib.parse.unquote(at.path[3:])
                    if path in tests.files:
                        kind = {"js": "text/javascript", "json": "application/json", "txt": "text/plain"}.get(path.rsplit(".", 1)[-1], "application/octet-stream")
                        return self.answer(tests.files[path], kind)
                self.answer("no such thing", "text/plain", 404)

            def do_POST(self):
                at = urllib.parse.urlsplit(self.path)
                body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
                if at.path == "/done" and at.query in runs:
                    runs[at.query].done(json.loads(body))
                    return self.answer("{}")
                self.answer("no such thing", "text/plain", 404)

        class Quiet(http.server.ThreadingHTTPServer):
            def handle_error(self, *a):
                pass  # A browser that is stopped drops its connections.

        self.http = Quiet(("127.0.0.1", 0), Handler)
        self.http.daemon_threads = True
        threading.Thread(target=self.http.serve_forever, daemon=True).start()

    def go(self, which, start, stop, longest):
        """Has a browser go through a set. `start(url)` opens the page, `stop()` ends it if it still is there.
        Answers with the score and what failed, or None if the browser never ran a test."""
        key = f"{which}-{len(self.runs)}"
        run = self.runs[key] = Run(self.tests.sets[which])
        end = time.time() + longest
        while not run.over() and time.time() < end:
            run.heard = time.time()
            try:
                start(f"http://127.0.0.1:{self.http.server_port}/?{key}")
                while not run.over() and time.time() < end and time.time() - run.heard < QUIET:
                    time.sleep(0.2)
            finally:
                stop()
            # Nothing at all came of it: the browser cannot run the page.
            if not run.went and not run.out and len(run.left) == run.total:
                return None
        if not run.went:
            return None
        return run.score(), sorted(p for p, ok in run.went.items() if not ok) + sorted(t["path"] for t in self.tests.sets[which] if t["path"] not in run.went)
