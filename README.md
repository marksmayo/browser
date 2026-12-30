# browser

<!-- badges:start -->
[![CI](https://github.com/marksmayo/browser/actions/workflows/ci.yml/badge.svg)](https://github.com/marksmayo/browser/actions/workflows/ci.yml)
[![license: MIT](https://img.shields.io/badge/license-MIT-blue)](LICENSE)
[![platforms: Windows | macOS | Linux](https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux-555)](https://github.com/marksmayo/browser/actions/workflows/ci.yml)
[![engine: from scratch](https://img.shields.io/badge/engine-from%20scratch-8a2be2)](ROADMAP.md)
[![Last commit](https://img.shields.io/github/last-commit/marksmayo/browser)](https://github.com/marksmayo/browser/commits/main)

[![Acid1: pass](https://img.shields.io/badge/Acid1-pass-brightgreen)](#podium)
[![Acid2: pass](https://img.shields.io/badge/Acid2-pass-brightgreen)](#podium)
[![Acid3: 100/100](https://img.shields.io/badge/Acid3-100%2F100-brightgreen)](#podium)
[![HTML5test: 262/555](https://img.shields.io/badge/HTML5test-262%2F555-yellow)](#podium)
[![install size: 13.1 MB](https://img.shields.io/badge/install%20size-13.1%20MB-informational)](#podium)

[![lines of code: 33,746](https://img.shields.io/badge/lines%20of%20code-33%2C746-informational)](https://github.com/marksmayo/browser)
[![Rust: 28,163](https://img.shields.io/badge/Rust-28%2C163-dea584?logo=rust&logoColor=white)](https://github.com/marksmayo/browser/search?l=Rust)
[![JavaScript: 4,415](https://img.shields.io/badge/JavaScript-4%2C415-f1e05a?logo=javascript&logoColor=white)](https://github.com/marksmayo/browser/search?l=JavaScript)
[![Python: 1,043](https://img.shields.io/badge/Python-1%2C043-3572a5?logo=python&logoColor=white)](https://github.com/marksmayo/browser/search?l=Python)
[![YAML: 122](https://img.shields.io/badge/YAML-122-cb171e?logo=yaml&logoColor=white)](https://github.com/marksmayo/browser/search?l=YAML)
[![CSS: 3](https://img.shields.io/badge/CSS-3-663399?logo=css&logoColor=white)](https://github.com/marksmayo/browser/search?l=CSS)
<!-- badges:end -->

A cross-platform web browser with its own engine, written from scratch in Rust and built to be fast.

Nothing is borrowed from an existing engine: the HTML parser, CSS parser, selector matching, cascade,
layout (blocks, floats, inline text, tables, positioning) and the software rasteriser all live in this
repository. It runs on Windows, macOS and Linux as a single small executable.

<!-- podium:start -->

## Podium

<table>
<tr><td align="center" valign="bottom"><br><br>🥈<br><b>Edge</b><br>52 gold, 6 silver, 1 bronze</td><td align="center" valign="bottom">🥇<br><b>Chrome</b><br>53 gold, 31 silver, 5 bronze<br><br></td><td align="center" valign="bottom"><br><br><br>🥉<br><b>Firefox</b><br>48 gold, 11 silver, 30 bronze</td></tr>
<tr><td align="center">2nd</td><td align="center">1st</td><td align="center">3rd</td></tr>
</table>

| Place | Browser | 🥇 Gold | 🥈 Silver | 🥉 Bronze | Total |
|---:|---|---:|---:|---:|---:|
| 1 | Chrome | 53 | 31 | 5 | 89 |
| 2 | Edge | 52 | 6 | 1 | 59 |
| 3 | Firefox | 48 | 11 | 30 | 89 |
| 4 | browser (ours) | 39 | 25 | 0 | 64 |

Standings are ordered by golds, then silvers, then bronzes.

### Measured events

Ranked on results from the CI run (Linux, Windows, macOS; averaged where an event ran on more than one system). Lower is better for time, memory and size; higher is better for scores.

| Event | 🥇 Gold | 🥈 Silver | 🥉 Bronze | 4th |
|---|---|---|---|---|
| **Speed** | | | | |
| Launch to pixels: blank page | browser (ours) (19 ms) | Chrome (1147 ms) | Firefox (1549 ms) | Edge (1716 ms) |
| Launch to pixels: long article | browser (ours) (33 ms) | Chrome (1287 ms) | Firefox (1759 ms) | Edge (1879 ms) |
| Launch to pixels: 1,500-row table | browser (ours) (72 ms) | Chrome (1319 ms) | Firefox (1616 ms) | Edge (2050 ms) |
| Launch to pixels: 600 floats | browser (ours) (25 ms) | Chrome (1154 ms) | Firefox (1297 ms) | Edge (1737 ms) |
| Launch to pixels: deeply nested boxes | browser (ours) (23 ms) | Chrome (1117 ms) | Firefox (1207 ms) | Edge (1929 ms) |
| Launch to pixels: 55,000-node document | browser (ours) (130 ms) | Chrome (1454 ms) | Firefox (1475 ms) | Edge (2142 ms) |
| Launch to pixels: 3,000 rows built by JavaScript | browser (ours) (513 ms) | Chrome (1170 ms) | Firefox (1516 ms) | Edge (1798 ms) |
| Launch to pixels: 1,500 style rules on 4,000 elements | browser (ours) (113 ms) | Chrome (1209 ms) | Firefox (1600 ms) | Edge (2001 ms) |
| Launch to pixels: 1,500 overlapping positioned boxes | browser (ours) (30 ms) | Chrome (1245 ms) | Firefox (1365 ms) | Edge (1911 ms) |
| Launch to pixels: 18,000 inline spans and links | browser (ours) (99 ms) | Chrome (1320 ms) | Firefox (1419 ms) | Edge (2239 ms) |
| Launch to pixels: 200 PNG images | browser (ours) (36 ms) | Firefox (1123 ms) | Chrome (1150 ms) | Edge (1778 ms) |
| Launch to pixels: 1,200 form controls | browser (ours) (28 ms) | Chrome (1171 ms) | Firefox (1638 ms) | Edge (1944 ms) |
| Launch to pixels: JavaScript computation (sieve, sort, strings, JSON) | browser (ours) (761 ms) | Chrome (1368 ms) | Firefox (1526 ms) | Edge (1770 ms) |
| Launch to pixels: DOM queries and updates from JavaScript | browser (ours) (388 ms) | Chrome (1209 ms) | Firefox (1274 ms) | Edge (1846 ms) |
| **Memory** | | | | |
| Peak memory: blank page | browser (ours) (8 MB) | Chrome (168 MB) | Firefox (193 MB) | Edge (235 MB) |
| Peak memory: long article | browser (ours) (19 MB) | Chrome (189 MB) | Firefox (206 MB) | Edge (262 MB) |
| Peak memory: 1,500-row table | browser (ours) (37 MB) | Firefox (207 MB) | Chrome (287 MB) | Edge (374 MB) |
| Peak memory: 600 floats | browser (ours) (18 MB) | Chrome (179 MB) | Firefox (228 MB) | Edge (256 MB) |
| Peak memory: deeply nested boxes | browser (ours) (15 MB) | Chrome (179 MB) | Firefox (218 MB) | Edge (255 MB) |
| Peak memory: 55,000-node document | browser (ours) (82 MB) | Chrome (247 MB) | Firefox (263 MB) | Edge (319 MB) |
| Peak memory: 3,000 rows built by JavaScript | browser (ours) (61 MB) | Firefox (203 MB) | Chrome (215 MB) | Edge (291 MB) |
| Peak memory: 1,500 style rules on 4,000 elements | browser (ours) (47 MB) | Chrome (221 MB) | Firefox (230 MB) | Edge (297 MB) |
| Peak memory: 1,500 overlapping positioned boxes | browser (ours) (16 MB) | Chrome (186 MB) | Firefox (224 MB) | Edge (261 MB) |
| Peak memory: 18,000 inline spans and links | browser (ours) (69 MB) | Chrome (231 MB) | Firefox (235 MB) | Edge (304 MB) |
| Peak memory: 200 PNG images | browser (ours) (15 MB) | Chrome (177 MB) | Firefox (224 MB) | Edge (258 MB) |
| Peak memory: 1,200 form controls | browser (ours) (20 MB) | Chrome (190 MB) | Firefox (204 MB) | Edge (269 MB) |
| Peak memory: JavaScript computation (sieve, sort, strings, JSON) | browser (ours) (40 MB) | Chrome (172 MB) | Firefox (209 MB) | Edge (249 MB) |
| Peak memory: DOM queries and updates from JavaScript | browser (ours) (43 MB) | Chrome (192 MB) | Firefox (227 MB) | Edge (267 MB) |
| **Footprint** | | | | |
| Install size | browser (ours) (13.1 MB) | Firefox (401.7 MB) | Chrome (578.8 MB) | Edge (938.0 MB) |
| Processes started to show one page | browser (ours) (1) | Firefox (6) | Chrome (12) | Edge (15) |
| CPU time to show the 55,000-node document | browser (ours) (126 ms) | Chrome (1845 ms) | Firefox (2108 ms) | Edge (2780 ms) |
| Disk written by a first run (new profile) | browser (ours) (0.0 MB) | Chrome (2.9 MB) | Edge (5.5 MB) | Firefox (14.1 MB) |
| **Conformance** | | | | |
| Acid3 score (out of 100) | browser (ours) (100) | Chrome (96), Firefox (96), Edge (96) |  |  |
| HTML5test score (out of 555) | Chrome (521), Edge (521) |  | Firefox (513) | browser (ours) (262) |
| CSS3 Test (percent of CSS features recognised) | Chrome (73%), Edge (73%) |  | Firefox (68%) | browser (ours) (no result) |
| Web Platform Tests: DOM subset (subtests passed) | Chrome (13763), Firefox (13763), Edge (13763) |  |  | browser (ours) (2658) |
| Web Platform Tests: WebRTC subset (subtests passed) | Firefox (265) | Chrome (220), Edge (220) |  | browser (ours) (no result) |
| Octane 2.0 JavaScript score | Chrome (51188) | Edge (49937) | Firefox (38129) | browser (ours) (no result) |
| Speedometer 3.1 (runs per minute) | Chrome (18.6) | Edge (15.0) | Firefox (12.3) | browser (ours) (no result) |

### Feature events

🥇 has the feature, 🥈 has it partly, blank means not at all. There is no bronze in a feature event.

✅ marks a feature that we and at least one other browser have in full. Those 23 are not events and earn no medals: the tick only shows who has them in full.

| Event | browser (ours) | Chrome | Firefox | Edge | Notes |
|---|:---:|:---:|:---:|:---:|---|
| **HTML** | | | | | |
| HTML parsing with implied tags and error recovery | 🥈 | 🥇 | 🥇 | 🥇 | No adoption-agency or foster-parenting yet |
| Character references | 🥈 | 🥇 | 🥇 | 🥇 | Common named entities only |
| Forms: rendering | ✅ | ✅ | ✅ | ✅ |  |
| Forms: typing and submission | 🥈 | 🥇 | 🥇 | 🥇 | Ours: text editing with selection, clipboard and undo, lists, checkboxes, validation, keyboard focus, GET and POST; no date, colour or file pickers, no contenteditable |
| XML and XHTML documents | 🥈 | 🥇 | 🥇 | 🥇 | Ours: strict namespace-aware parser, used for documents in frames; no XSLT or DTD entities |
| Frames (iframe, object) | 🥈 | 🥇 | 🥇 | 🥇 | Ours: frame documents load, run scripts and can be scripted, but are not drawn |
| **CSS** | | | | | |
| Cascade, specificity, inheritance, !important | ✅ | ✅ | ✅ | ✅ |  |
| Block layout, margin collapsing, floats (Acid1) | ✅ | ✅ | ✅ | ✅ |  |
| Relative, absolute and fixed positioning | ✅ | ✅ | ✅ | ✅ |  |
| Selectors Level 3 | 🥈 | 🥇 | 🥇 | 🥇 | Ours: all of it but :visited, ::first-line and ::first-letter |
| Tables | ✅ | ✅ | ✅ | ✅ |  |
| Generated content (::before, ::after) | 🥈 | 🥇 | 🥇 | 🥇 | No counters |
| Media queries | 🥈 | 🥇 | 🥇 | 🥇 | Width, height, orientation and colour features, tested when the page loads; not re-tested on resize |
| Flexbox | 🥈 | 🥇 | 🥇 | 🥇 | Ours: rows, columns, wrapping, alignment, gaps and flexible sizes; not yet checked against the flexbox test suite |
| Grid | 🥈 | 🥇 | 🥇 | 🥇 | Ours: named lines and areas, flexible and repeated tracks, dense packing; subgrid for columns only |
| Web fonts (@font-face) | 🥈 | 🥇 | 🥇 | 🥇 | Ours: TrueType, OpenType, WOFF and WOFF2, variable weights, unicode-range; no font-feature-settings |
| Rounded corners, shadows, gradients | ✅ | ✅ | ✅ | ✅ |  |
| Transforms, transitions, animations | 🥈 | 🥇 | 🥇 | 🥇 | Ours: transitions, @keyframes, element.animate() and 2D transforms; 3D ones are flattened |
| Custom properties and calc() | ✅ | ✅ | ✅ | ✅ |  |
| CSS Object Model (styleSheets, insertRule, getComputedStyle) | 🥈 | 🥇 | 🥇 | 🥇 | Ours: rules can be read, inserted and deleted; computed values for the properties the engine supports |
| Multi-column layout |  | 🥇 | 🥇 | 🥇 |  |
| Sticky positioning | 🥈 | 🥇 | 🥇 | 🥇 | Ours: boxes stick to the top of the window; not to other edges or inside scrolling boxes |
| Filters, blend modes and masks | 🥈 | 🥇 | 🥇 | 🥇 | Ours: every filter function, backdrop-filter, mix-blend-mode, one mask image or gradient; no SVG filters |
| Print and paged media |  | 🥇 | 🥇 | 🥇 |  |
| **Text** | | | | | |
| Latin text layout with system fonts | ✅ | ✅ | ✅ | ✅ |  |
| Complex shaping, bidirectional text, font fallback |  | 🥇 | 🥇 | 🥇 |  |
| **Scripting** | | | | | |
| JavaScript JIT compiler |  | 🥇 | 🥇 | 🥇 | Ours runs JavaScript in the Boa interpreter |
| JavaScript | ✅ | ✅ | ✅ | ✅ |  |
| DOM and Web APIs | 🥈 | 🥇 | 🥇 | 🥇 | Ours: core DOM, events, ranges, timers, fetch, storage, History, observers (mutation, resize, intersection, performance), custom elements; no canvas, workers, IndexedDB or media APIs |
| WebAssembly |  | 🥇 | 🥇 | 🥇 |  |
| Modern ECMAScript (ES2015 and later) | 🥈 | 🥇 | 🥇 | 🥇 | Ours: the Boa interpreter passes most, not all, of the test262 suite |
| Scripts keep running after load (timers, input events) | ✅ | ✅ | ✅ | ✅ |  |
| ES modules and dynamic import | ✅ | ✅ | ✅ | ✅ |  |
| Web Workers and Service Workers |  | 🥇 | 🥇 | 🥇 |  |
| Fetch, XMLHttpRequest and WebSockets | ✅ | ✅ | ✅ | ✅ |  |
| Web Components (custom elements, shadow DOM) | 🥈 | 🥇 | 🥇 | 🥇 | Ours: custom elements; no shadow DOM |
| IndexedDB and Web Storage | 🥈 | 🥇 | 🥇 | 🥇 | Ours: localStorage and sessionStorage; no IndexedDB |
| **Browser** | | | | | |
| Extensions (WebExtensions) | 🥈 | 🥇 | 🥇 | 🥇 | Ours: content scripts, injected styles, storage and i18n; no background scripts, toolbar buttons or request blocking yet |
| Installs both Chrome (.crx) and Firefox (.xpi) extension packages | 🥈 | 🥈 | 🥈 | 🥈 | Chrome and Edge take Chrome packages, Firefox takes its own; ours unpacks both but runs only the parts listed above |
| Address bar, back/forward, reload, link navigation | ✅ | ✅ | ✅ | ✅ |  |
| Tabs | ✅ | ✅ | ✅ | ✅ |  |
| Bookmarks and history | 🥈 | 🥇 | 🥇 | 🥇 | Session history only |
| Find in page, text selection, copy |  | 🥇 | 🥇 | 🥇 |  |
| Downloads and printing |  | 🥇 | 🥇 | 🥇 |  |
| Developer tools |  | 🥇 | 🥇 | 🥇 |  |
| Accessibility tree and screen-reader support |  | 🥇 | 🥇 | 🥇 |  |
| Process sandboxing and site isolation |  | 🥇 | 🥇 | 🥇 |  |
| Headless screenshots from the command line | ✅ | ✅ | ✅ | ✅ |  |
| Private browsing mode |  | 🥇 | 🥇 | 🥇 |  |
| Password manager and sync across devices |  | 🥇 | 🥇 | 🥇 |  |
| Installable web apps (PWA) |  | 🥇 | 🥈 | 🥇 | Firefox: limited on desktop |
| Tracker blocking on by default |  |  | 🥇 | 🥇 | Chrome does not block trackers by default |
| Reader mode |  | 🥇 | 🥇 | 🥇 |  |
| Keyboard shortcuts for tabs and navigation | ✅ | ✅ | ✅ | ✅ |  |
| **Graphics and media** | | | | | |
| PNG images | ✅ | ✅ | ✅ | ✅ |  |
| JPEG, GIF, WebP, AVIF images | 🥈 | 🥇 | 🥇 | 🥇 | Ours: JPEG, WebP and the first frame of a GIF; no AVIF or animation |
| SVG | 🥈 | 🥇 | 🥇 | 🥇 | Ours: inline and as images, with shapes, gradients, patterns, clipping, masks and text; no filters, markers or text on a path |
| Canvas 2D and WebGL | 🥈 | 🥇 | 🥇 | 🥇 | Ours: canvas 2D; no WebGL |
| Audio and video playback |  | 🥇 | 🥇 | 🥇 |  |
| GPU-accelerated compositing |  | 🥇 | 🥇 | 🥇 | We rasterise on the CPU |
| WebRTC |  | 🥇 | 🥇 | 🥇 |  |
| WebGPU |  | 🥇 | 🥈 | 🥇 | Firefox: shipped on some platforms only |
| Web Audio |  | 🥇 | 🥇 | 🥇 |  |
| Built-in PDF viewer |  | 🥇 | 🥇 | 🥇 |  |
| **Networking** | | | | | |
| HTTPS with TLS 1.3 | ✅ | ✅ | ✅ | ✅ |  |
| HTTP/2 and HTTP/3 |  | 🥇 | 🥇 | 🥇 |  |
| Cookies and persistent storage | ✅ | ✅ | ✅ | ✅ |  |
| HTTP cache | ✅ | ✅ | ✅ | ✅ |  |
| Device APIs (WebUSB, Web Serial, Web Bluetooth) |  | 🥇 |  | 🥇 | Firefox does not implement these |
| Proxy and custom certificate settings |  | 🥇 | 🥇 | 🥇 |  |
| **Footprint** | | | | | |
| Single self-contained executable | 🥇 |  |  |  |  |
| No telemetry, accounts or background services | 🥇 |  |  |  | The others collect telemetry by default |
| Engine written in a memory-safe language | 🥇 | 🥈 | 🥈 | 🥈 | The others are mostly C++ with some Rust components |
| Fully open source | ✅ | partly | ✅ | partly | Chromium is open; the Chrome and Edge products are not |
| Starts in under 100 ms | 🥇 |  |  |  | Measured in the launch benchmarks above |
| Runs as a single process | 🥇 |  |  |  | The others start several helper processes |
| Builds from source in minutes with one command | 🥇 |  | 🥈 |  | cargo build; the others need hours and a large toolchain |
| **Rendering tests** | | | | | |
| Acid1 renders correctly | ✅ | ✅ | ✅ | ✅ | |
| Acid2 renders correctly | ✅ | ✅ | ✅ | ✅ | |

Our column is kept in step with the code by hand; the Chrome, Firefox and Edge feature columns are curated and may lag their latest releases. Chrome, Firefox and Edge are complete browsers with JIT-compiling JavaScript engines, GPU compositors and sandboxes, so they do far more work at start-up than this engine does yet: the speed and memory medals will get harder to keep as features land. Generated by `scripts/podium.py`.

<!-- podium:end -->

## Where it stands

This is an early engine, and the numbers below are measured, not aspirational.

| Goal | Today |
|---|---|
| Acid1 | Passes: 98.9% of pixels identical to Chrome's render (Firefox scores 98.4% on the same measure; the rest is font anti-aliasing) |
| Acid2 | Passes: the smiley face renders correctly, 99.93% of pixels identical to Chrome's render (Firefox: 99.92%) |
| Acid3 | 100/100 on the test's own score (Chrome, Firefox and Edge score 96/100 today). The pixel-perfect final render the test also asks for is not checked yet |
| HTML5test | 80/555 (Chrome and Edge 523, Firefox 515): the test now runs, but most of the APIs it looks for are not built yet |
| JavaScript | Runs, in the Boa interpreter (no JIT). Ordinary page scripts are quick enough that the script-built benchmark page still wins on CI; heavy computation is far slower than in the others |
| Speed | 9x to 40x faster from launch to pixels than Chrome, Firefox and Edge on the benchmark pages |
| Memory | 2 to 60 MB against 105 to 250 MB for the others (memory unique to the process tree) |
| Install size | 10 MB against 365 MB to 2.3 GB |

The speed and size results come with an obvious caveat: Chrome, Firefox and Edge are complete browsers
with JIT-compiling JavaScript engines, GPU compositors and sandboxes. This engine does much less, so it has much less to
start up. The benchmark pages only use features all four browsers support, so the output is comparable,
but the gap will narrow as features land. The CI run on every push keeps the comparison honest.

## Results

Every push runs three jobs in GitHub Actions (see the run summary for the tables):

* **Benchmark** on Linux, Windows and macOS: launch-to-pixels time and peak memory for this browser,
  Chrome, Firefox and Edge across fourteen generated pages (layout, style matching, painting, images,
  forms and three JavaScript workloads), plus install size, process count, CPU time and first-run disk use.
* **Conformance**: Acid1, Acid2, Acid3, HTML5test, CSS3 Test, Octane 2.0, Speedometer 3.1 and fixed
  subsets of the Web Platform Tests (DOM, WebRTC), with scores read back from each browser.
* **Build and test** on all three platforms.

A final job regenerates the podium above from those results and commits it.

## Build and run

```sh
cargo build --release

# Open a window
./target/release/browser https://example.com

# Render to a PNG without a window
./target/release/browser --screenshot=out.png --window-size=1024,768 https://example.com

# Per-phase timings (parse, style, layout, paint) as JSON on stderr
./target/release/browser --screenshot=out.png --timing page.html
```

![The browser window](docs/window.png)

### Extensions

Chrome packages (`.crx`, `.zip` or an unpacked folder) and Firefox packages (`.xpi`) both load:

```sh
./target/release/browser --install-extension=examples/extensions/reading-mode   # keep it in the profile
./target/release/browser --load-extension=some-addon.xpi https://example.com    # this run only
./target/release/browser --list-extensions
./target/release/browser --remove-extension=ID
```

`about:extensions` lists what is loaded. So far an extension's content scripts and styles run on the
pages its match patterns cover, with `chrome.*` / `browser.*` `storage`, `i18n` and `runtime.getURL`;
background scripts, toolbar buttons and request blocking are still to come (see [ROADMAP.md](ROADMAP.md)).

In the window: `Ctrl+L` focuses the address bar, `Ctrl+T` / `Ctrl+W` open and close tabs, `Ctrl+Tab`
switches between them, `Alt+Left` / `Alt+Right` go back and forward, `F5`
reloads, and the mouse wheel, arrow keys, `PageUp` / `PageDown`, `Home` and `End` scroll.

## Run the comparisons yourself

```sh
pip install psutil pillow selenium
python bench/gen_pages.py        # generate the page corpus
python bench/run.py              # time, memory and install size against installed browsers
python conformance/run.py        # Acid1-3, HTML5test, CSS3 Test, Octane, Speedometer, WPT subsets
python scripts/podium.py         # rebuild the podium from results/*.json
python scripts/badges.py         # rebuild the badges, lines of code included
```

## How it is put together

| File | What it does |
|---|---|
| `src/html.rs` | HTML tokenizer and tree builder (implied tags, raw text, entities, error recovery) |
| `src/dom.rs` | Arena-backed DOM |
| `src/css.rs` | CSS tokenizer, parser with forward-compatible error recovery, selectors, value parsing |
| `src/style.rs` | Selector matching, cascade, inheritance, user-agent stylesheet, presentational hints |
| `src/layout.rs` | Box tree, block layout with margin collapsing, floats, line boxes, tables, positioning |
| `src/paint.rs` | Software rasteriser and painter in CSS painting order |
| `src/font.rs` | Font discovery, metrics and glyph cache |
| `src/net.rs` | `http(s):`, `file:`, `data:` loading |
| `src/xml.rs` | Strict, namespace-aware XML parser (XHTML and SVG documents) |
| `src/js.rs` | JavaScript: the [Boa](https://boajs.dev) engine and the native DOM primitives it calls |
| `src/dom.js` | The DOM API itself (nodes, events, traversal, ranges, timers, style sheets, SVG interfaces), written in JavaScript on those primitives |
| `src/ext.rs` | Extensions: `.crx` / `.xpi` unpacking, manifests, match patterns, the installed set |
| `src/shell.rs` | Window: tabs, toolbar, address bar, scrolling and navigation |

Layout, style and painting are written from scratch. JavaScript is the one borrowed part: it runs in Boa,
an engine written in Rust, and starts only when a page actually has a script, so script-free pages pay
nothing for it.

Why it is fast: one process, no intermediate display list, layout in a single top-down pass, fonts
loaded lazily from known paths instead of scanning the system, a glyph cache, and rule matching indexed
by id, class and tag.

## Roadmap

See [ROADMAP.md](ROADMAP.md) for everything still to do, including support for Chrome and Firefox
extensions. Next up: scripts that keep running after load, HTML5test features (canvas, storage, forms),
image formats and web fonts, flexbox and grid.

## Licence

MIT. See [LICENSE](LICENSE).
