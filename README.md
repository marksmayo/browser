# browser

A cross-platform web browser with its own engine, written from scratch in Rust and built to be fast.

Nothing is borrowed from an existing engine: the HTML parser, CSS parser, selector matching, cascade,
layout (blocks, floats, inline text, tables, positioning) and the software rasteriser all live in this
repository. It runs on Windows, macOS and Linux as a single small executable.

<!-- podium:start -->

## Podium

<table>
<tr><td align="center" valign="bottom"><br><br>🥈<br><b>Edge</b><br>37 gold, 2 silver, 0 bronze</td><td align="center" valign="bottom">🥇<br><b>Chrome</b><br>37 gold, 11 silver, 4 bronze<br><br></td><td align="center" valign="bottom"><br><br><br>🥉<br><b>Firefox</b><br>36 gold, 5 silver, 10 bronze</td></tr>
<tr><td align="center">2nd</td><td align="center">1st</td><td align="center">3rd</td></tr>
</table>

| Place | Browser | 🥇 Gold | 🥈 Silver | 🥉 Bronze | Total |
|---:|---|---:|---:|---:|---:|
| 1 | Chrome | 37 | 11 | 4 | 52 |
| 2 | Edge | 37 | 2 | 0 | 39 |
| 3 | Firefox | 36 | 5 | 10 | 51 |
| 4 | browser (ours) | 18 | 8 | 0 | 26 |

Standings are ordered by golds, then silvers, then bronzes.

### Measured events

Ranked on results from the CI run (Linux, Windows; averaged where an event ran on more than one system). Lower is better for time, memory and size; higher is better for scores.

| Event | 🥇 Gold | 🥈 Silver | 🥉 Bronze | 4th |
|---|---|---|---|---|
| **Speed** | | | | |
| Launch to pixels: blank page | browser (ours) (13 ms) | Chrome (922 ms) | Firefox (1020 ms) | Edge (1615 ms) |
| Launch to pixels: long article | browser (ours) (30 ms) | Chrome (997 ms) | Firefox (1037 ms) | Edge (1751 ms) |
| Launch to pixels: 1,500-row table | browser (ours) (92 ms) | Firefox (1048 ms) | Chrome (1141 ms) | Edge (1801 ms) |
| Launch to pixels: 600 floats | browser (ours) (31 ms) | Firefox (1001 ms) | Chrome (1005 ms) | Edge (1670 ms) |
| Launch to pixels: deeply nested boxes | browser (ours) (23 ms) | Chrome (977 ms) | Firefox (1318 ms) | Edge (1663 ms) |
| Launch to pixels: 55,000-node document | browser (ours) (108 ms) | Chrome (1124 ms) | Firefox (1484 ms) | Edge (1913 ms) |
| **Memory** | | | | |
| Peak memory: blank page | browser (ours) (4 MB) | Chrome (169 MB) | Firefox (205 MB) | Edge (235 MB) |
| Peak memory: long article | browser (ours) (17 MB) | Chrome (187 MB) | Firefox (231 MB) | Edge (260 MB) |
| Peak memory: 1,500-row table | browser (ours) (27 MB) | Firefox (228 MB) | Chrome (281 MB) | Edge (375 MB) |
| Peak memory: 600 floats | browser (ours) (14 MB) | Chrome (181 MB) | Firefox (218 MB) | Edge (252 MB) |
| Peak memory: deeply nested boxes | browser (ours) (12 MB) | Chrome (183 MB) | Firefox (199 MB) | Edge (254 MB) |
| Peak memory: 55,000-node document | browser (ours) (64 MB) | Chrome (246 MB) | Firefox (255 MB) | Edge (323 MB) |
| **Footprint** | | | | |
| Install size | browser (ours) (3.6 MB) | Firefox (337.8 MB) | Chrome (491.1 MB) | Edge (928.9 MB) |
| **Conformance** | | | | |
| Acid3 score (out of 100) | Chrome (96), Firefox (96), Edge (96) |  |  | browser (ours) (0, cannot run it yet) |
| HTML5test score (out of 555) | Chrome (521), Edge (521) |  | Firefox (513) | browser (ours) (0, cannot run it yet) |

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
| JavaScript |  | 🥇 | 🥇 | 🥇 |  |
| DOM and Web APIs |  | 🥇 | 🥇 | 🥇 |  |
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
| Tabs |  | 🥇 | 🥇 | 🥇 |  |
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
| Acid1 renders correctly | 🥇 | 🥇 |  | 🥇 | |

Left out because all four browsers take gold: Forms: rendering; Cascade, specificity, inheritance, !important; Block layout, margin collapsing, floats (Acid1); Latin text layout with system fonts; PNG images; HTTPS with TLS 1.3; Address bar, back/forward, reload, link navigation; Headless screenshots from the command line; Acid2 (all four render it correctly).

Our column is kept in step with the code by hand; the Chrome, Firefox and Edge feature columns are curated and may lag their latest releases. Chrome, Firefox and Edge are complete browsers with JavaScript engines, GPU compositors and sandboxes, so they do far more work at start-up than this engine does yet: the speed and memory medals will get harder to keep as features land. Generated by `scripts/podium.py`.

<!-- podium:end -->

## Where it stands

This is an early engine, and the numbers below are measured, not aspirational.

| Goal | Today |
|---|---|
| Acid1 | Passes: 98.9% of pixels identical to Chrome's render (Firefox scores 98.4% on the same measure; the rest is font anti-aliasing) |
| Acid2 | Passes: the smiley face renders correctly, 99.93% of pixels identical to Chrome's render (Firefox: 99.92%) |
| Acid3 | 0/100: needs JavaScript and the DOM APIs, which do not exist yet (Chrome, Firefox and Edge score 96/100 today) |
| HTML5test | 0/555: needs JavaScript (Chrome and Edge 523, Firefox 515) |
| Speed | 9x to 40x faster from launch to pixels than Chrome, Firefox and Edge on the benchmark pages |
| Memory | 2 to 60 MB against 105 to 250 MB for the others (memory unique to the process tree) |
| Install size | 2.6 MB against 365 MB to 2.3 GB |

The speed and size results come with an obvious caveat: Chrome, Firefox and Edge are complete browsers
with JavaScript engines, GPU compositors and sandboxes. This engine does much less, so it has much less to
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

In the window: `Ctrl+L` focuses the address bar, `Alt+Left` / `Alt+Right` go back and forward, `F5`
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
| `src/shell.rs` | Window, address bar, scrolling and navigation |

Why it is fast: one process, no intermediate display list, layout in a single top-down pass, fonts
loaded lazily from known paths instead of scanning the system, a glyph cache, and rule matching indexed
by id, class and tag.

## Roadmap

1. A JavaScript engine and DOM bindings, which unlock Acid3 and HTML5test.
2. JPEG/GIF/WebP, web fonts, flexbox and grid.
3. Tabs, text selection, find in page.

## Licence

MIT. See [LICENSE](LICENSE).
