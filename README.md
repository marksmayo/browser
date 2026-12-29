# browser

A cross-platform web browser with its own engine, written from scratch in Rust and built to be fast.

Nothing is borrowed from an existing engine: the HTML parser, CSS parser, selector matching, cascade,
layout (blocks, floats, inline text, tables, positioning) and the software rasteriser all live in this
repository. It runs on Windows, macOS and Linux as a single small executable.

<!-- podium:start -->

## Podium

<table>
<tr><td align="center" valign="bottom"><br><br>🥈<br><b>Firefox</b><br>35 gold, 3 silver, 14 bronze</td><td align="center" valign="bottom">🥇<br><b>Chrome</b><br>35 gold, 15 silver, 2 bronze<br><br></td><td align="center" valign="bottom"><br><br><br>🥉<br><b>Edge</b><br>35 gold, 2 silver, 0 bronze</td></tr>
<tr><td align="center">2nd</td><td align="center">1st</td><td align="center">3rd</td></tr>
</table>

| Place | Browser | 🥇 Gold | 🥈 Silver | 🥉 Bronze | Total |
|---:|---|---:|---:|---:|---:|
| 1 | Chrome | 35 | 15 | 2 | 52 |
| 2 | Firefox | 35 | 3 | 14 | 52 |
| 3 | Edge | 35 | 2 | 0 | 37 |
| 4 | browser (ours) | 19 | 9 | 0 | 28 |

Standings are ordered by golds, then silvers, then bronzes.

### Measured events

Ranked on results from the CI run (Linux, Windows, macOS; averaged where an event ran on more than one system). Lower is better for time, memory and size; higher is better for scores.

| Event | 🥇 Gold | 🥈 Silver | 🥉 Bronze | 4th |
|---|---|---|---|---|
| **Speed** | | | | |
| Launch to pixels: blank page | browser (ours) (16 ms) | Chrome (1145 ms) | Firefox (1538 ms) | Edge (1703 ms) |
| Launch to pixels: long article | browser (ours) (30 ms) | Chrome (1182 ms) | Firefox (1342 ms) | Edge (1895 ms) |
| Launch to pixels: 1,500-row table | browser (ours) (55 ms) | Chrome (1342 ms) | Firefox (1585 ms) | Edge (2111 ms) |
| Launch to pixels: 600 floats | browser (ours) (24 ms) | Chrome (1153 ms) | Firefox (1526 ms) | Edge (1832 ms) |
| Launch to pixels: deeply nested boxes | browser (ours) (22 ms) | Chrome (1200 ms) | Firefox (1387 ms) | Edge (1783 ms) |
| Launch to pixels: 55,000-node document | browser (ours) (102 ms) | Chrome (1421 ms) | Firefox (1634 ms) | Edge (2135 ms) |
| Launch to pixels: 3,000 rows built by JavaScript | browser (ours) (649 ms) | Chrome (1232 ms) | Firefox (1507 ms) | Edge (2028 ms) |
| **Memory** | | | | |
| Peak memory: blank page | browser (ours) (6 MB) | Chrome (168 MB) | Firefox (198 MB) | Edge (235 MB) |
| Peak memory: long article | browser (ours) (18 MB) | Chrome (186 MB) | Firefox (225 MB) | Edge (261 MB) |
| Peak memory: 1,500-row table | browser (ours) (28 MB) | Firefox (205 MB) | Chrome (278 MB) | Edge (387 MB) |
| Peak memory: 600 floats | browser (ours) (14 MB) | Chrome (178 MB) | Firefox (200 MB) | Edge (257 MB) |
| Peak memory: deeply nested boxes | browser (ours) (13 MB) | Chrome (180 MB) | Firefox (229 MB) | Edge (257 MB) |
| Peak memory: 55,000-node document | browser (ours) (68 MB) | Chrome (242 MB) | Firefox (255 MB) | Edge (320 MB) |
| Peak memory: 3,000 rows built by JavaScript | browser (ours) (47 MB) | Chrome (225 MB) | Firefox (227 MB) | Edge (287 MB) |
| **Footprint** | | | | |
| Install size | browser (ours) (10.2 MB) | Firefox (401.7 MB) | Chrome (578.8 MB) | Edge (938.0 MB) |
| **Conformance** | | | | |
| Acid3 score (out of 100) | Chrome (96), Firefox (96), Edge (96) |  |  | browser (ours) (90) |
| HTML5test score (out of 555) | Chrome (523), Edge (523) |  | Firefox (515) | browser (ours) (80) |

### Feature events

🥇 has the feature, 🥈 has it partly, blank means not at all. There is no bronze in a feature event.

| Event | browser (ours) | Chrome | Firefox | Edge | Notes |
|---|:---:|:---:|:---:|:---:|---|
| **HTML** | | | | | |
| HTML parsing with implied tags and error recovery | 🥈 | 🥇 | 🥇 | 🥇 | No adoption-agency or foster-parenting yet |
| Character references | 🥈 | 🥇 | 🥇 | 🥇 | Common named entities only |
| Forms: typing and submission |  | 🥇 | 🥇 | 🥇 |  |
| **CSS** | | | | | |
| Relative, absolute and fixed positioning | 🥈 | 🥇 | 🥇 | 🥇 | Fixed boxes do not stay put while scrolling |
| Selectors Level 3 | 🥈 | 🥇 | 🥇 | 🥇 | No :hover/:focus/:visited state |
| Tables | 🥈 | 🥇 | 🥇 | 🥇 | Auto layout with col/rowspan; no collapsed borders |
| Generated content (::before, ::after) | 🥈 | 🥇 | 🥇 | 🥇 | No counters |
| Media queries | 🥈 | 🥇 | 🥇 | 🥇 | Media types only |
| Flexbox |  | 🥇 | 🥇 | 🥇 |  |
| Grid |  | 🥇 | 🥇 | 🥇 |  |
| Web fonts (@font-face) |  | 🥇 | 🥇 | 🥇 |  |
| Rounded corners, shadows, gradients |  | 🥇 | 🥇 | 🥇 |  |
| Transforms, transitions, animations |  | 🥇 | 🥇 | 🥇 |  |
| Custom properties and calc() |  | 🥇 | 🥇 | 🥇 |  |
| **Text** | | | | | |
| Complex shaping, bidirectional text, font fallback |  | 🥇 | 🥇 | 🥇 |  |
| **Scripting** | | | | | |
| JavaScript JIT compiler |  | 🥇 | 🥇 | 🥇 | Ours runs JavaScript in the Boa interpreter |
| DOM and Web APIs | 🥈 | 🥇 | 🥇 | 🥇 | Ours: core DOM, events, traversal, ranges, timers, XMLHttpRequest; no canvas, storage, workers or media APIs |
| WebAssembly |  | 🥇 | 🥇 | 🥇 |  |
| **Graphics and media** | | | | | |
| JPEG, GIF, WebP, AVIF images |  | 🥇 | 🥇 | 🥇 |  |
| SVG |  | 🥇 | 🥇 | 🥇 |  |
| Canvas 2D and WebGL |  | 🥇 | 🥇 | 🥇 |  |
| Audio and video playback |  | 🥇 | 🥇 | 🥇 |  |
| GPU-accelerated compositing |  | 🥇 | 🥇 | 🥇 | We rasterise on the CPU |
| **Networking** | | | | | |
| HTTP/2 and HTTP/3 |  | 🥇 | 🥇 | 🥇 |  |
| Cookies and persistent storage |  | 🥇 | 🥇 | 🥇 |  |
| HTTP cache |  | 🥇 | 🥇 | 🥇 |  |
| **Browser** | | | | | |
| Bookmarks and history | 🥈 | 🥇 | 🥇 | 🥇 | Session history only |
| Find in page, text selection, copy |  | 🥇 | 🥇 | 🥇 |  |
| Downloads and printing |  | 🥇 | 🥇 | 🥇 |  |
| Developer tools |  | 🥇 | 🥇 | 🥇 |  |
| Extensions |  | 🥇 | 🥇 | 🥇 |  |
| Accessibility tree and screen-reader support |  | 🥇 | 🥇 | 🥇 |  |
| Process sandboxing and site isolation |  | 🥇 | 🥇 | 🥇 |  |
| **Footprint** | | | | | |
| Single self-contained executable | 🥇 |  |  |  |  |
| No telemetry, accounts or background services | 🥇 |  |  |  | The others collect telemetry by default |
| Engine written in a memory-safe language | 🥇 | 🥈 | 🥈 | 🥈 | The others are mostly C++ with some Rust components |
| Fully open source | 🥇 | 🥈 | 🥇 | 🥈 | Chromium is open; the Chrome and Edge products are not |

Left out because all four browsers take gold: Forms: rendering; Cascade, specificity, inheritance, !important; Block layout, margin collapsing, floats (Acid1); Latin text layout with system fonts; JavaScript; PNG images; HTTPS with TLS 1.3; Address bar, back/forward, reload, link navigation; Tabs; Headless screenshots from the command line; Acid1 (all four render it correctly); Acid2 (all four render it correctly).

Our column is kept in step with the code by hand; the Chrome, Firefox and Edge feature columns are curated and may lag their latest releases. Chrome, Firefox and Edge are complete browsers with JIT-compiling JavaScript engines, GPU compositors and sandboxes, so they do far more work at start-up than this engine does yet: the speed and memory medals will get harder to keep as features land. Generated by `scripts/podium.py`.

<!-- podium:end -->

## Where it stands

This is an early engine, and the numbers below are measured, not aspirational.

| Goal | Today |
|---|---|
| Acid1 | Passes: 98.9% of pixels identical to Chrome's render (Firefox scores 98.4% on the same measure; the rest is font anti-aliasing) |
| Acid2 | Passes: the smiley face renders correctly, 99.93% of pixels identical to Chrome's render (Firefox: 99.92%) |
| Acid3 | 90/100 (Chrome, Firefox and Edge score 96/100 today). Still failing: SVG DOM, media queries, a few layout-dependent checks |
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

* **Benchmark** on Linux, Windows and macOS: launch-to-pixels time, peak memory and install size for
  this browser, Chrome, Firefox and Edge across six generated pages (blank, long article, 1,500-row
  table, 600 floats, deep nesting, 55,000-node document).
* **Conformance**: Acid1, Acid2, Acid3 and HTML5test, with scores read back from each browser.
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

In the window: `Ctrl+L` focuses the address bar, `Ctrl+T` / `Ctrl+W` open and close tabs, `Ctrl+Tab`
switches between them, `Alt+Left` / `Alt+Right` go back and forward, `F5`
reloads, and the mouse wheel, arrow keys, `PageUp` / `PageDown`, `Home` and `End` scroll.

## Run the comparisons yourself

```sh
pip install psutil pillow selenium
python bench/gen_pages.py        # generate the page corpus
python bench/run.py              # time, memory and install size against installed browsers
python conformance/run.py        # Acid1-3 and HTML5test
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
| `src/js.rs` | JavaScript: the [Boa](https://boajs.dev) engine and the native DOM primitives it calls |
| `src/dom.js` | The DOM API itself (nodes, events, traversal, ranges, timers), written in JavaScript on those primitives |
| `src/shell.rs` | Window: tabs, toolbar, address bar, scrolling and navigation |

Layout, style and painting are written from scratch. JavaScript is the one borrowed part: it runs in Boa,
an engine written in Rust, and starts only when a page actually has a script, so script-free pages pay
nothing for it.

Why it is fast: one process, no intermediate display list, layout in a single top-down pass, fonts
loaded lazily from known paths instead of scanning the system, a glyph cache, and rule matching indexed
by id, class and tag.

## Roadmap

1. The last Acid3 tests: SVG DOM, media queries, layout of frames and images loaded by script.
2. HTML5test: forms and input types, canvas, storage, the newer element and parsing rules.
3. JPEG/GIF/WebP, web fonts, flexbox and grid.
4. Scripts that keep running after load (timers and events in the window), text selection, find in page.

## Licence

MIT. See [LICENSE](LICENSE).
