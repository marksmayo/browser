# browser

A cross-platform web browser with its own engine, written from scratch in Rust and built to be fast.

Nothing is borrowed from an existing engine: the HTML parser, CSS parser, selector matching, cascade,
layout (blocks, floats, inline text, tables, positioning) and the software rasteriser all live in this
repository. It runs on Windows, macOS and Linux as a single small executable.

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

See [FEATURES.md](FEATURES.md) for the feature medal table: gold where a browser has a feature, silver
where it partly does, nothing where it does not.

## Results

Every push runs three jobs in GitHub Actions (see the run summary for the tables):

* **Benchmark** on Linux, Windows and macOS: launch-to-pixels time, peak memory and install size for
  this browser, Chrome, Firefox and Edge across six generated pages (blank, long article, 1,500-row
  table, 600 floats, deep nesting, 55,000-node document).
* **Conformance**: Acid1, Acid2, Acid3 and HTML5test, with scores read back from each browser.
* **Build and test** on all three platforms.

Sample from a local Windows 11 run (median of cold runs, milliseconds):

| Page | browser | Chrome | Firefox | Edge |
|---|---:|---:|---:|---:|
| blank | 47 | 2372 | 3169 | 1976 |
| nested | 64 | 1141 | 2332 | 1860 |
| floats | 70 | 1420 | 3200 | 2180 |
| article | 119 | 1397 | n/a | 2710 |
| table | 194 | 2290 | 3124 | 2986 |
| big (55k nodes) | 195 | 1778 | 2716 | 2787 |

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
python features/medals.py        # regenerate FEATURES.md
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
