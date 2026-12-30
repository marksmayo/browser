# browser

A cross-platform web browser with its own engine, written from scratch in Rust and built to be fast.

Nothing is borrowed from an existing engine: the HTML parser, CSS parser, selector matching, cascade,
layout (blocks, floats, inline text, tables, positioning) and the software rasteriser all live in this
repository. It runs on Windows, macOS and Linux as a single small executable.

<!-- podium:start -->

## Podium

<table>
<tr><td align="center" valign="bottom"><br><br>🥈<br><b>Edge</b><br>59 gold, 7 silver, 1 bronze</td><td align="center" valign="bottom">🥇<br><b>Chrome</b><br>60 gold, 32 silver, 5 bronze<br><br></td><td align="center" valign="bottom"><br><br><br>🥉<br><b>Firefox</b><br>56 gold, 11 silver, 30 bronze</td></tr>
<tr><td align="center">2nd</td><td align="center">1st</td><td align="center">3rd</td></tr>
</table>

| Place | Browser | 🥇 Gold | 🥈 Silver | 🥉 Bronze | Total |
|---:|---|---:|---:|---:|---:|
| 1 | Chrome | 60 | 32 | 5 | 97 |
| 2 | Edge | 59 | 7 | 1 | 67 |
| 3 | Firefox | 56 | 11 | 30 | 97 |
| 4 | browser (ours) | 40 | 28 | 0 | 68 |

Standings are ordered by golds, then silvers, then bronzes.

### Measured events

Ranked on results from the CI run (Linux, Windows, macOS; averaged where an event ran on more than one system). Lower is better for time, memory and size; higher is better for scores.

| Event | 🥇 Gold | 🥈 Silver | 🥉 Bronze | 4th |
|---|---|---|---|---|
| **Speed** | | | | |
| Launch to pixels: blank page | browser (ours) (25 ms) | Chrome (1042 ms) | Firefox (1477 ms) | Edge (1572 ms) |
| Launch to pixels: long article | browser (ours) (28 ms) | Chrome (1143 ms) | Firefox (1418 ms) | Edge (1978 ms) |
| Launch to pixels: 1,500-row table | browser (ours) (60 ms) | Chrome (1156 ms) | Firefox (1533 ms) | Edge (1795 ms) |
| Launch to pixels: 600 floats | browser (ours) (23 ms) | Chrome (1090 ms) | Firefox (1490 ms) | Edge (1677 ms) |
| Launch to pixels: deeply nested boxes | browser (ours) (21 ms) | Chrome (1033 ms) | Firefox (1621 ms) | Edge (1627 ms) |
| Launch to pixels: 55,000-node document | browser (ours) (103 ms) | Chrome (1120 ms) | Firefox (1208 ms) | Edge (1677 ms) |
| Launch to pixels: 3,000 rows built by JavaScript | browser (ours) (525 ms) | Chrome (1249 ms) | Firefox (1614 ms) | Edge (1671 ms) |
| Launch to pixels: 1,500 style rules on 4,000 elements | browser (ours) (99 ms) | Chrome (1153 ms) | Firefox (1505 ms) | Edge (1705 ms) |
| Launch to pixels: 1,500 overlapping positioned boxes | browser (ours) (27 ms) | Chrome (1180 ms) | Firefox (1469 ms) | Edge (1637 ms) |
| Launch to pixels: 18,000 inline spans and links | browser (ours) (80 ms) | Firefox (1109 ms) | Chrome (1164 ms) | Edge (1640 ms) |
| Launch to pixels: 200 PNG images | browser (ours) (34 ms) | Chrome (1095 ms) | Firefox (1204 ms) | Edge (1681 ms) |
| Launch to pixels: 1,200 form controls | browser (ours) (26 ms) | Chrome (1158 ms) | Firefox (1276 ms) | Edge (1674 ms) |
| Launch to pixels: JavaScript computation (sieve, sort, strings, JSON) | browser (ours) (637 ms) | Chrome (1128 ms) | Firefox (1455 ms) | Edge (1692 ms) |
| Launch to pixels: DOM queries and updates from JavaScript | browser (ours) (328 ms) | Chrome (1080 ms) | Firefox (1556 ms) | Edge (1607 ms) |
| **Memory** | | | | |
| Peak memory: blank page | browser (ours) (5 MB) | Chrome (162 MB) | Firefox (211 MB) | Edge (236 MB) |
| Peak memory: long article | browser (ours) (20 MB) | Chrome (188 MB) | Firefox (228 MB) | Edge (267 MB) |
| Peak memory: 1,500-row table | browser (ours) (34 MB) | Firefox (223 MB) | Chrome (289 MB) | Edge (388 MB) |
| Peak memory: 600 floats | browser (ours) (16 MB) | Chrome (177 MB) | Firefox (222 MB) | Edge (255 MB) |
| Peak memory: deeply nested boxes | browser (ours) (16 MB) | Chrome (178 MB) | Firefox (211 MB) | Edge (263 MB) |
| Peak memory: 55,000-node document | browser (ours) (77 MB) | Chrome (247 MB) | Firefox (260 MB) | Edge (325 MB) |
| Peak memory: 3,000 rows built by JavaScript | browser (ours) (53 MB) | Chrome (214 MB) | Firefox (228 MB) | Edge (290 MB) |
| Peak memory: 1,500 style rules on 4,000 elements | browser (ours) (44 MB) | Chrome (216 MB) | Firefox (235 MB) | Edge (306 MB) |
| Peak memory: 1,500 overlapping positioned boxes | browser (ours) (11 MB) | Chrome (187 MB) | Firefox (211 MB) | Edge (264 MB) |
| Peak memory: 18,000 inline spans and links | browser (ours) (63 MB) | Firefox (229 MB) | Chrome (229 MB) | Edge (317 MB) |
| Peak memory: 200 PNG images | browser (ours) (13 MB) | Chrome (180 MB) | Firefox (206 MB) | Edge (264 MB) |
| Peak memory: 1,200 form controls | browser (ours) (14 MB) | Chrome (187 MB) | Firefox (229 MB) | Edge (271 MB) |
| Peak memory: JavaScript computation (sieve, sort, strings, JSON) | browser (ours) (38 MB) | Chrome (173 MB) | Firefox (204 MB) | Edge (259 MB) |
| Peak memory: DOM queries and updates from JavaScript | browser (ours) (39 MB) | Chrome (188 MB) | Firefox (234 MB) | Edge (275 MB) |
| **Footprint** | | | | |
| Install size | browser (ours) (11.8 MB) | Firefox (401.7 MB) | Chrome (578.8 MB) | Edge (938.0 MB) |
| Processes started to show one page | browser (ours) (1) | Firefox (6) | Chrome (12) | Edge (15) |
| CPU time to show the 55,000-node document | browser (ours) (92 ms) | Chrome (1699 ms) | Firefox (1949 ms) | Edge (2574 ms) |
| Disk written by a first run (new profile) | browser (ours) (0.0 MB) | Chrome (2.9 MB) | Edge (5.7 MB) | Firefox (14.8 MB) |
| **Conformance** | | | | |
| Acid3 score (out of 100) | browser (ours) (100) | Chrome (96), Firefox (96), Edge (96) |  |  |
| HTML5test score (out of 555) | Chrome (521), Edge (521) |  | Firefox (513) | browser (ours) (207) |
| CSS3 Test (percent of CSS features recognised) | Chrome (73%), Edge (73%) |  | Firefox (68%) | browser (ours) (no result) |
| Web Platform Tests: DOM subset (subtests passed) | Chrome (13763), Firefox (13763), Edge (13763) |  |  | browser (ours) (2658) |
| Web Platform Tests: WebRTC subset (subtests passed) | Firefox (265) | Chrome (220), Edge (220) |  | browser (ours) (no result) |
| Octane 2.0 JavaScript score | Chrome (71590) | Edge (70196) | Firefox (51118) | browser (ours) (no result) |
| Speedometer 3.1 (runs per minute) | Chrome (24.7) | Edge (20.8) | Firefox (17.4) | browser (ours) (no result) |

### Feature events

🥇 has the feature, 🥈 has it partly, blank means not at all. There is no bronze in a feature event.

| Event | browser (ours) | Chrome | Firefox | Edge | Notes |
|---|:---:|:---:|:---:|:---:|---|
| **HTML** | | | | | |
| HTML parsing with implied tags and error recovery | 🥈 | 🥇 | 🥇 | 🥇 | No adoption-agency or foster-parenting yet |
| Character references | 🥈 | 🥇 | 🥇 | 🥇 | Common named entities only |
| Forms: typing and submission | 🥈 | 🥇 | 🥇 | 🥇 | Ours: text editing with selection, clipboard and undo, lists, checkboxes, validation, keyboard focus, GET and POST; no date, colour or file pickers, no contenteditable |
| XML and XHTML documents | 🥈 | 🥇 | 🥇 | 🥇 | Ours: strict namespace-aware parser, used for documents in frames; no XSLT or DTD entities |
| Frames (iframe, object) | 🥈 | 🥇 | 🥇 | 🥇 | Ours: frame documents load, run scripts and can be scripted, but are not drawn |
| **CSS** | | | | | |
| Selectors Level 3 | 🥈 | 🥇 | 🥇 | 🥇 | Ours: all of it but :visited, ::first-line and ::first-letter |
| Tables | 🥈 | 🥇 | 🥇 | 🥇 | Auto layout with col/rowspan; no collapsed borders |
| Generated content (::before, ::after) | 🥈 | 🥇 | 🥇 | 🥇 | No counters |
| Media queries | 🥈 | 🥇 | 🥇 | 🥇 | Width, height, orientation and colour features, tested when the page loads; not re-tested on resize |
| Flexbox | 🥈 | 🥇 | 🥇 | 🥇 | Ours: rows, columns, wrapping, alignment, gaps and flexible sizes; not yet checked against the flexbox test suite |
| Grid | 🥈 | 🥇 | 🥇 | 🥇 | Ours: explicit tracks, placement by line and automatic placement; no named areas or subgrid |
| Web fonts (@font-face) | 🥈 | 🥇 | 🥇 | 🥇 | Ours: TrueType, OpenType, WOFF and WOFF2, variable weights, unicode-range; no font-feature-settings |
| Transforms, transitions, animations | 🥈 | 🥇 | 🥇 | 🥇 | Ours: transitions, @keyframes, element.animate() and 2D transforms; 3D ones are flattened |
| Custom properties and calc() | 🥈 | 🥇 | 🥇 | 🥇 | Ours: var(), fallbacks, calc(), min(), max() and clamp(); no registered properties (@property) |
| CSS Object Model (styleSheets, insertRule, getComputedStyle) | 🥈 | 🥇 | 🥇 | 🥇 | Ours: rules can be read, inserted and deleted; computed values for the properties the engine supports |
| Multi-column layout |  | 🥇 | 🥇 | 🥇 |  |
| Sticky positioning | 🥈 | 🥇 | 🥇 | 🥇 | Ours: boxes stick to the top of the window; not to other edges or inside scrolling boxes |
| Filters, blend modes and masks | 🥈 | 🥇 | 🥇 | 🥇 | Ours: every filter function, backdrop-filter, mix-blend-mode, one mask image or gradient; no SVG filters |
| Print and paged media |  | 🥇 | 🥇 | 🥇 |  |
| **Text** | | | | | |
| Complex shaping, bidirectional text, font fallback |  | 🥇 | 🥇 | 🥇 |  |
| **Scripting** | | | | | |
| JavaScript JIT compiler |  | 🥇 | 🥇 | 🥇 | Ours runs JavaScript in the Boa interpreter |
| DOM and Web APIs | 🥈 | 🥇 | 🥇 | 🥇 | Ours: core DOM, events, ranges, timers, fetch, storage, History, observers (mutation, resize, intersection, performance), custom elements; no canvas, workers, IndexedDB or media APIs |
| WebAssembly |  | 🥇 | 🥇 | 🥇 |  |
| Modern ECMAScript (ES2015 and later) | 🥈 | 🥇 | 🥇 | 🥇 | Ours: the Boa interpreter passes most, not all, of the test262 suite |
| Scripts keep running after load (timers, input events) | 🥈 | 🥇 | 🥇 | 🥇 | Ours: timers, clicks, keys, scroll and resize reach the page in the window; no hover, focus or typing into fields yet |
| **Browser** | | | | | |
| Extensions (WebExtensions) | 🥈 | 🥇 | 🥇 | 🥇 | Ours: content scripts, injected styles, storage and i18n; no background scripts, toolbar buttons or request blocking yet |
| Installs both Chrome (.crx) and Firefox (.xpi) extension packages | 🥈 | 🥈 | 🥈 | 🥈 | Chrome and Edge take Chrome packages, Firefox takes its own; ours unpacks both but runs only the parts listed above |
| **Scripting** | | | | | |
| ES modules and dynamic import |  | 🥇 | 🥇 | 🥇 |  |
| Web Workers and Service Workers |  | 🥇 | 🥇 | 🥇 |  |
| Fetch, XMLHttpRequest and WebSockets | 🥈 | 🥇 | 🥇 | 🥇 | Ours: fetch and XMLHttpRequest; no WebSockets |
| Web Components (custom elements, shadow DOM) | 🥈 | 🥇 | 🥇 | 🥇 | Ours: custom elements; no shadow DOM |
| IndexedDB and Web Storage | 🥈 | 🥇 | 🥇 | 🥇 | Ours: localStorage and sessionStorage; no IndexedDB |
| **Graphics and media** | | | | | |
| JPEG, GIF, WebP, AVIF images | 🥈 | 🥇 | 🥇 | 🥇 | Ours: JPEG, WebP and the first frame of a GIF; no AVIF or animation |
| SVG | 🥈 | 🥇 | 🥇 | 🥇 | Ours: inline and as images, with paths, basic shapes, <use>, fills and strokes; no gradients, text, clipping or filters |
| Canvas 2D and WebGL |  | 🥇 | 🥇 | 🥇 |  |
| Audio and video playback |  | 🥇 | 🥇 | 🥇 |  |
| GPU-accelerated compositing |  | 🥇 | 🥇 | 🥇 | We rasterise on the CPU |
| WebRTC |  | 🥇 | 🥇 | 🥇 |  |
| WebGPU |  | 🥇 | 🥈 | 🥇 | Firefox: shipped on some platforms only |
| Web Audio |  | 🥇 | 🥇 | 🥇 |  |
| Built-in PDF viewer |  | 🥇 | 🥇 | 🥇 |  |
| **Networking** | | | | | |
| HTTP/2 and HTTP/3 |  | 🥇 | 🥇 | 🥇 |  |
| Cookies and persistent storage |  | 🥇 | 🥇 | 🥇 |  |
| HTTP cache |  | 🥇 | 🥇 | 🥇 |  |
| Device APIs (WebUSB, Web Serial, Web Bluetooth) |  | 🥇 |  | 🥇 | Firefox does not implement these |
| Proxy and custom certificate settings |  | 🥇 | 🥇 | 🥇 |  |
| **Browser** | | | | | |
| Bookmarks and history | 🥈 | 🥇 | 🥇 | 🥇 | Session history only |
| Find in page, text selection, copy |  | 🥇 | 🥇 | 🥇 |  |
| Downloads and printing |  | 🥇 | 🥇 | 🥇 |  |
| Developer tools |  | 🥇 | 🥇 | 🥇 |  |
| Accessibility tree and screen-reader support |  | 🥇 | 🥇 | 🥇 |  |
| Process sandboxing and site isolation |  | 🥇 | 🥇 | 🥇 |  |
| Private browsing mode |  | 🥇 | 🥇 | 🥇 |  |
| Password manager and sync across devices |  | 🥇 | 🥇 | 🥇 |  |
| Installable web apps (PWA) |  | 🥇 | 🥈 | 🥇 | Firefox: limited on desktop |
| Tracker blocking on by default |  |  | 🥇 | 🥇 | Chrome does not block trackers by default |
| Reader mode |  | 🥇 | 🥇 | 🥇 |  |
| **Footprint** | | | | | |
| Single self-contained executable | 🥇 |  |  |  |  |
| No telemetry, accounts or background services | 🥇 |  |  |  | The others collect telemetry by default |
| Engine written in a memory-safe language | 🥇 | 🥈 | 🥈 | 🥈 | The others are mostly C++ with some Rust components |
| Fully open source | 🥇 | 🥈 | 🥇 | 🥈 | Chromium is open; the Chrome and Edge products are not |
| Starts in under 100 ms | 🥇 |  |  |  | Measured in the launch benchmarks above |
| Runs as a single process | 🥇 |  |  |  | The others start several helper processes |
| Builds from source in minutes with one command | 🥇 |  | 🥈 |  | cargo build; the others need hours and a large toolchain |

Left out because all four browsers take gold: Forms: rendering; Cascade, specificity, inheritance, !important; Block layout, margin collapsing, floats (Acid1); Relative, absolute and fixed positioning; Rounded corners, shadows, gradients; Latin text layout with system fonts; JavaScript; PNG images; HTTPS with TLS 1.3; Address bar, back/forward, reload, link navigation; Tabs; Headless screenshots from the command line; Keyboard shortcuts for tabs and navigation; Acid1 (all four render it correctly); Acid2 (all four render it correctly).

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
