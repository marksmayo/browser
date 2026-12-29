# Feature medal table

🥇 has the feature, 🥈 has it partly, blank means not at all.
8 events where all four browsers take gold are left out, because they do not separate the field.

## Medal count

| Browser | 🥇 Gold | 🥈 Silver | No medal |
|---|---:|---:|---:|
| browser (ours) | 7 | 8 | 26 |
| Chrome | 34 | 2 | 5 |
| Firefox | 35 | 1 | 5 |
| Edge | 34 | 2 | 5 |

## HTML

| Event | browser (ours) | Chrome | Firefox | Edge | Notes |
|---|:---:|:---:|:---:|:---:|---|
| HTML parsing with implied tags and error recovery | 🥈 | 🥇 | 🥇 | 🥇 | No adoption-agency or foster-parenting yet |
| Character references | 🥈 | 🥇 | 🥇 | 🥇 | Common named entities only |
| Forms: typing and submission |  | 🥇 | 🥇 | 🥇 |  |

## CSS

| Event | browser (ours) | Chrome | Firefox | Edge | Notes |
|---|:---:|:---:|:---:|:---:|---|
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

## Text

| Event | browser (ours) | Chrome | Firefox | Edge | Notes |
|---|:---:|:---:|:---:|:---:|---|
| Complex shaping, bidirectional text, font fallback |  | 🥇 | 🥇 | 🥇 |  |

## Scripting

| Event | browser (ours) | Chrome | Firefox | Edge | Notes |
|---|:---:|:---:|:---:|:---:|---|
| JavaScript |  | 🥇 | 🥇 | 🥇 |  |
| DOM and Web APIs |  | 🥇 | 🥇 | 🥇 |  |
| WebAssembly |  | 🥇 | 🥇 | 🥇 |  |

## Graphics and media

| Event | browser (ours) | Chrome | Firefox | Edge | Notes |
|---|:---:|:---:|:---:|:---:|---|
| JPEG, GIF, WebP, AVIF images |  | 🥇 | 🥇 | 🥇 |  |
| SVG |  | 🥇 | 🥇 | 🥇 |  |
| Canvas 2D and WebGL |  | 🥇 | 🥇 | 🥇 |  |
| Audio and video playback |  | 🥇 | 🥇 | 🥇 |  |
| GPU-accelerated compositing |  | 🥇 | 🥇 | 🥇 | We rasterise on the CPU |

## Networking

| Event | browser (ours) | Chrome | Firefox | Edge | Notes |
|---|:---:|:---:|:---:|:---:|---|
| HTTP/2 and HTTP/3 |  | 🥇 | 🥇 | 🥇 |  |
| Cookies and persistent storage |  | 🥇 | 🥇 | 🥇 |  |
| HTTP cache |  | 🥇 | 🥇 | 🥇 |  |

## Browser

| Event | browser (ours) | Chrome | Firefox | Edge | Notes |
|---|:---:|:---:|:---:|:---:|---|
| Tabs |  | 🥇 | 🥇 | 🥇 |  |
| Bookmarks and history | 🥈 | 🥇 | 🥇 | 🥇 | Session history only |
| Find in page, text selection, copy |  | 🥇 | 🥇 | 🥇 |  |
| Downloads and printing |  | 🥇 | 🥇 | 🥇 |  |
| Developer tools |  | 🥇 | 🥇 | 🥇 |  |
| Extensions |  | 🥇 | 🥇 | 🥇 |  |
| Accessibility tree and screen-reader support |  | 🥇 | 🥇 | 🥇 |  |
| Process sandboxing and site isolation |  | 🥇 | 🥇 | 🥇 |  |

## Footprint

| Event | browser (ours) | Chrome | Firefox | Edge | Notes |
|---|:---:|:---:|:---:|:---:|---|
| Launch to first pixels in under 250 ms | 🥇 |  |  |  | Measured by the benchmark job |
| Install size under 10 MB | 🥇 |  |  |  | Measured by the benchmark job |
| Under 50 MB of memory for a simple page | 🥇 |  |  |  | Measured by the benchmark job |
| Single self-contained executable | 🥇 |  |  |  |  |
| No telemetry, accounts or background services | 🥇 |  |  |  | The others collect telemetry by default |
| Engine written in a memory-safe language | 🥇 | 🥈 | 🥈 | 🥈 | The others are mostly C++ with some Rust components |
| Fully open source | 🥇 | 🥈 | 🥇 | 🥈 | Chromium is open; the Chrome and Edge products are not |

Our column is updated by hand as features land and should match what the code does today. The Chrome, Firefox and Edge columns are curated and may lag their latest releases. Generated from `features/features.json` by `features/medals.py`.
