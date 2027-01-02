# Roadmap

What is still to do, in rough priority order inside each section. The medal table in the
README is the scoreboard: every item here should end up moving an event there.

## How long it will take

**About 240 hours of work, which is likely to be one to two weeks** (estimated on 1 January 2027).
That is with coding agents doing the work, about three at a time:

- Three at a time without a pause would be under 4 days, and one at a time 11 days.
- The rest is an allowance, not a measurement: for merging and review, waiting for CI, builds that slow each
  other down on one machine, limits on use, and work that has to be done again.
- The sixteen largest tasks (XL) are close to half of the hours, and some wait for others, so more
  agents do not help in proportion. If they go badly, it is three weeks or more.

It covers building and testing, not what only people can do or decide: buying signing certificates (4.24),
accounts and servers for updates and sync (4.12, 4.23), trying out televisions, cameras, screen readers and
Macs by hand, licences for patented codecs such as H.264 and AAC (3.52, 3.53), what Google allows for casting
(4.18), and an outside review of security before anyone relies on the JIT and the sandbox (3.8, 4.22). Nor is
it the end of the work: the web's standards go on changing, and "done" here means as listed, not equal to
Chrome in every page.

| Section | Tasks | S | M | L | XL | Hours |
|---|---:|---:|---:|---:|---:|---:|
| 1. Targets | 1 | 1 | 0 | 0 | 0 | 0.5 |
| 2. Extensions | 10 | 0 | 5 | 5 | 0 | 17.5 |
| 3. Engine | 70 | 15 | 32 | 12 | 11 | 157.5 |
| 4. Browser features | 22 | 6 | 6 | 6 | 4 | 56 |
| 5. Benchmarks | 6 | 3 | 3 | 0 | 0 | 4.5 |
| 6. Housekeeping | 4 | 1 | 3 | 0 | 0 | 3.5 |
| **All** | **113** | **26** | **49** | **23** | **15** | **239.5** |

**Sizes** are working time for one coding agent, with its tests, builds and fixes:

| Size | About | What it looks like |
|:---:|---:|---|
| S | half an hour | one place in the code, a few hundred lines at most |
| M | 1 hour | a feature inside one part of the browser |
| L | 2½ hours | a new part, or a change through several |
| XL | 8 hours | a system of its own, built and hardened in stages |

The sizes were judged task by task; the hours come from the times between commits here. Tables and
ES modules took about 10 minutes each, Web Workers 20, canvas with more of SVG 30, IndexedDB 45; the PDF viewer
had 14,500 lines after an hour and a half and was not finished. The hours above are longer than those times,
because what is left is harder, has to be held to the standards' own tests, and is built on a machine
that several agents share. S to L rest on
more examples than XL, which is the weakest guess: one of those can miss by far.

**Numbers** stay with a task for good: a finished one is taken out of its table and its number is not
used again. *Under way* means that work exists on a branch that is not merged; its full size is still counted.

## 1. Targets we have committed to

These are results of the work below, so they have no size of their own except where one is given.

| # | Target | Now | What is left | Size |
|---|---|---|---|:---:|
| 1.1 | Acid1 | 99.98% pixel match with Chrome on Windows; about the same is to be expected of the Ubuntu run | Edges of single letters that DirectWrite puts a sixth of a pixel further. Text is drawn as each system's other browsers draw it (`src/raster.rs`). Left: on Windows the first letters of a page take some milliseconds more than they did, for the instructions in the font | – |
| 1.2 | Acid2 | 100.00% pixel match with Chrome on Windows, also scrolled and with the nose hovered; the Ubuntu run is still to confirm it | Nothing known | – |
| 1.3 | Acid3 | 99/100 on the score; 100 until `f793831` | The lost point is test 35, which wants the root element not to match `:first-child` (Selectors 3). Selectors 4 and the Web Platform Tests want it to match, and Chrome, Edge and Firefox fail test 35 the same way. Tests 22, 23 and 25 want names refused that the DOM Standard now takes, and that costs hundreds of Web Platform Tests: `OLD_NAMES` in `src/dom.js` chooses. Otherwise the finished page is its reference but for one pixel, which Chrome has too, and nothing is red after any test but the first box, which is to be. Left: some tests take longer than the 33 ms they may: 26 takes 0.5 to 0.7 s and 00 0.2 s, on a busy machine | S |
| 1.4 | HTML5test | 328 of 555 | Almost everything below feeds this: media, input types, service workers, WebRTC, WebGL | – |
| 1.5 | Medal table | Fifth of six | Every feature event where we hold silver or nothing is in section 3 or 4. No result yet in JetStream, MotionMark, Kraken, badssl.com and the WebRTC subset | – |
| 1.6 | Fastest | Ahead on launch, start-up, memory and install size | Keep it true as features land; JavaScript computation is behind (3.8, 3.9) | – |

## 2. Extensions (Chrome and Firefox)

Goal: install and run both Chrome extensions (`.crx`, Manifest V3) and Firefox add-ons (`.xpi`),
which share the WebExtensions model (see `src/ext.rs` and `examples/extensions/reading-mode`).

Done: **package loading** (`.crx` with version 2 and 3 headers, `.xpi`, `.zip` and unpacked folders;
`manifest.json` of Manifest V2 and V3, comments, `__MSG_` names, `browser_specific_settings`); the
**store on disk** (`--install-extension`, `--remove-extension`, `--list-extensions`, `--load-extension`);
**managing them** at `about:extensions` (what each may do in plain words, a switch, adding from a file, a folder
or a drop after a question, removing with what was stored; `src/ext/page.rs` says how it is kept from
web pages and extensions); **content scripts** in part (match patterns, `exclude_matches`, injected
CSS, `document_start` and later, `storage` kept on disk, `i18n`, `runtime.getURL`, `getManifest`).

| # | Task | Size |
|---|---|:---:|
| 2.1 | Checking package signatures | M |
| 2.3 | Content scripts: an isolated world of their own, `document_start` before the document is read, `all_frames`, `include_globs` | M |
| 2.4 | Background context: service worker (Chrome, V3), event page and background scripts (Firefox, V2), each with its own lifetime | L |
| 2.5 | API, `chrome.*` and `browser.*`: `runtime` messaging, `storage`, `tabs`, `scripting`, `action`, `alarms`, `i18n`, `permissions` | L |
| 2.6 | Request control: `declarativeNetRequest`, blocking `webRequest` | L |
| 2.7 | Extension UI: toolbar buttons, popups, options pages, context-menu entries, badges | L |
| 2.8 | Permissions: host checks on every call, `web_accessible_resources`, content security policy of extension pages | M |
| 2.9 | Further APIs: `cookies`, `downloads`, `history`, `bookmarks`, `commands`, side panels, native messaging, `devtools` | L |
| 2.10 | Installing from the Chrome Web Store and addons.mozilla.org, with updates | M |
| 2.11 | A test set of real extensions: a content blocker, a dark-mode styler, a password manager's content script | M |

## 3. Engine

### JavaScript and DOM

Done:
- Each tab's page runs on its own thread, so the window never waits for a page. `wheel` events, which a
  page can cancel to keep the window from scrolling.
- Requests by scripts, added scripts and added images load while the page goes on.
- **Brio, our own JavaScript engine** (`brio/`), runs all scripts. The README shows where it stands among
  the engines of [zoo.js.org](https://zoo.js.org/), by the tests of
  [javascript-zoo](https://github.com/ivankra/javascript-zoo), measured by CI. It has an interpreter, and a compiler to machine code for functions that run often, which
  has to be asked for.
- ES modules, dynamic `import()`, import maps, `defer` and ordered added scripts.
- `fetch`, `URL`, `FormData`, `MutationObserver`, `ResizeObserver`, `IntersectionObserver`,
  `PerformanceObserver`, storage, History API, custom elements, `Intl` (English only),
  `BroadcastChannel`, cookies, WebSocket, `EventSource`. Shadow DOM with slots, parts and
  constructed style sheets. Web Workers on threads of their own (ports, nested workers, modules,
  `importScripts`), `blob:` addresses, streams and compression. IndexedDB (`src/idb.rs`, `src/idb.js`),
  kept in a log file per database and shared by tabs and workers. `ElementInternals` (form values,
  validity, labels, the form callbacks, states for `:state()`). Service workers (`src/service.rs`,
  `src/service.js`): installing, updating, waiting and taking over, `fetch` events for pages, frames and what
  they load, navigation preload, messages, and registrations that last; the Cache API (`src/hoard.rs`), on
  disk for each origin and within a quota.
- Frames: a world of its own for each frame of the page's origin (globals, modules, timers, location,
  history, messages), drawn, scrolled, typed and tabbed into (`src/frames.rs`, `src/frames/`), with links that
  go where their target says. A frame of
  another origin is a page of its own (`src/apart.rs`): its own tree, script engine and thread, as a tab
  has, sharing with the page around it only pictures, input and messages. It scrolls, takes clicks and
  typing, follows its links, may refuse to be framed (`X-Frame-Options`, `frame-ancestors`), and sends
  the page around it elsewhere only after the user acted on it. An `<object>` shows a document as a frame does.
  Every token of `sandbox` counts, in the attribute and in a policy (`src/sandbox.rs`): what is without
  `allow-same-origin`, or came from a `data:` address, is of no origin and keeps nothing. `allow` and
  `Permissions-Policy` are kept for the microphone, the clipboard and sound that begins by itself
  (`src/policy.rs`). What a frame stores, cookies too, is kept apart by the site of the outermost page. Windows are
  counted, named and reached however far off they are (`src/apart/ways.rs`), a page and its frames go back and on
  together, and what is behind a frame without a background shows.
- Forms (`src/interact.rs`): typing, selection, clipboard, undo, lists, focus by mouse and Tab,
  validation, and sending by GET and POST, into frames too. Dates, times, months and weeks are typed part by part in the
  order the system writes them (`src/fields.rs`, `src/dates.rs`) or taken from a calendar or clock; colours
  are mixed or typed; text fields and sliders have their `<datalist>` (`src/pickers.rs`). Files come from the
  system's chooser (`src/shell/chooser.rs`) or are dropped on the page, which learns what is in them but not
  where they are (`src/files.rs`). A bubble at the first invalid field says what is wrong (`src/validity.rs`),
  and the caret blinks without the page being drawn again (`src/caret.rs`). Lists and pickers reach out of the
  frames they are in (`src/floats.rs`).
- Editing (`src/editing.rs`, `src/edit.js`, `src/selection.js`): `contenteditable` and `designMode`, `execCommand` and
  the questions that go with it, `beforeinput` with its ranges, an undo of its own, and pasting without scripts.
  Words that are misspelt are underlined there and in fields, and the menu has others for them (`src/spell.rs`): by
  the checker of Windows or macOS, or the Hunspell dictionaries that a Linux has. Nothing of it leaves the machine,
  and the words a user adds are kept in Swish's own profile.
- `alert`, `confirm` and `prompt` (`src/dialogs.rs`, `src/shell/dialogs.rs`): the script waits, the window and its
  other tabs do not; a tab that is not on show asks when it is looked at. Not from frames of another origin or
  in a sandbox without `allow-modals`, and a page that keeps asking can be told to stop.

| # | Task | Size |
|---|---|:---:|
| 3.1 | Touch and drag events | M |
| 3.2 | A module's imports fetched together and off the page's thread; response bodies that arrive in pieces; `async` scripts in markup, CSS modules, an audit of top-level `await` | M |
| 3.3 | Wrapper objects and removed nodes are never freed: collection for both | L |
| 3.5 | Shared workers; in service workers, answers that stream, `WindowClient.navigate`, `openWindow` and `focus`, the static router; the page's policy held against where a worker's answer came from | M |
| 3.6 | Live collections kept per collection, and undone only where a change reaches | S |
| 3.7 | Brio: the interpreter made faster. The aim, a zoo score of 3,200, is reached; most of what is left is in reading properties and in calls, which Richards and DeltaBlue, the slowest two, consist of | M |
| 3.8 | Brio: the baseline JIT compiler (`brio/src/jit/`) on by default: it is off unless `BRIO_JIT=on`. Needs 4.22, all tests run on Linux and on a real Mac, objects made without a call of Rust, and a look at small programs: most that end within milliseconds are 1 to 9% slower with it, though an empty one is not, so the time that compiling takes is the likely cause | L |
| 3.9 | Brio: an optimising compiler, with what the baseline learns about types | XL |
| 3.10 | Brio: the 4% of test262 that fail (`brio/tests/test262.rs` runs all of it; CI ranks the browsers on a tenth, and on the proposals, with `conformance/test262.py`): iterator helpers such as `Iterator.zip`, direct `eval`, `import defer`, `Array.fromAsync`, `await using`, `Atomics.waitAsync`. For `Temporal`: the calendars with months of their own, `toLocaleString`, and newer time zone rules than Windows has (its ICU is at 2022g) | M |
| 3.74 | `Temporal`: the rules of the time zones from a table of our own: those of Windows are years old, and some Linux systems lack the older names, such as `US/Pacific` (some 55 KB; `zone.rs` can read it already) | S |
| 3.75 | `Temporal`: the Chinese, Korean, Hebrew, Islamic, Persian, Coptic, Ethiopian and Indian calendars, and `toLocaleString` | M |
| 3.76 | `window.open`: a script opens a tab or a window of its own after the user has acted, with its name, `opener` and `noopener`, and `close()` | M |
| 3.78 | Pages nested too deep: between 10,000 and 20,000 elements within one another use up the stack, and the browser ends. Chrome's parser puts what is deeper than 512 side by side; what scripts nest needs a limit as well, in layout, style and painting | S |
| 3.11 | Brio: proper tail calls, decorators, `using`, async iterator helpers | M |
| 3.12 | `Intl` in the engine, and for locales other than English | L |
| 3.13 | WebAssembly: an interpreter of our own behind a `WebAssembly` object | L |
| 3.14 | WebAssembly compiled, once 3.8 is there | L |
| 3.15 | `beforeunload` with its "leave this page?", and `pagehide` and `unload`, none of which a page hears yet: the window has to ask the page before it closes a tab, goes elsewhere or quits, and not wait for one that does not answer. Dialogs of a frame that is of the page's origin but stands inside one of another | M |
| 3.17 | Frames, what is left: documents of one origin that are kept by different threads (one within a frame of another origin, or in two such frames) reaching into each other; scrolling a frame sideways, and `scrollIntoView` from a frame of another origin scrolling the page around it; frames where they were when a page is come back to from another; PDFs in a sandbox | M |
| 3.18 | Editing, what is left: lists made inside a `<p>` or a heading, and `formatBlock` on an item of a list, as Chrome has them; Delete before a table marking it; `insertHTML` of several paragraphs in the middle of a text. `src/testpages/editing/differs.txt` has each case | S |
| 3.19 | Folders that are empty within one that is dropped on a page, which are left out, and `webkitEntries`; the spelling checker tried on a real Mac, and on Linux with its dictionaries; an eyedropper, which only browsers made from Chromium have | S |
| 3.20 | Input methods, what is left: trying them by hand, as tests only play their events (Chinese, Japanese and Korean, dead keys, the emoji panel, where the list of candidates stands; on Windows, macOS and Linux); a press inside what is being put together, which ends it here and not in Chrome; the physical key in `code` of a `Process` key | S |

### HTML

Done: the HTML5 tree builder mends what is badly nested (the adoption agency, foster parenting,
elements that end their own kind); the full table of named character references. XML and XHTML documents
(`src/xml.rs`, `src/xmldoc.rs`) are read by the rules of XML, with namespaces, entities declared in the
document, limits on their growth and on depth; errors shown with their place; style sheets named by
`<?xml-stylesheet?>`, else a tree that folds; `@namespace`; XPath (`src/xpath.rs`); `XMLSerializer`. XSLT is not
planned: Chrome 158 and later are without it, and the others mean to follow.

| # | Task | Size |
|---|---|:---:|
| 3.21 | `<script>` that blocks the parser mid-document; `<frameset>` | M |
| 3.22 | Incremental parsing and rendering while the page downloads | L |
| 3.23 | The encodings of East Asia (Shift_JIS, EUC, Big5, GBK); for HTML, all beyond UTF-8 and Latin-1 | M |

### CSS and layout

Done:
- Flexbox (`src/flex.rs`), tables (`src/table.rs`: automatic and fixed layout, shared borders, captions, column and row
  groups), grid (`src/grid.rs`, `src/gridcss.rs`: named lines and areas, `minmax()`, `auto-fit`, dense packing,
  subgrids both ways, baselines, lines that hold what is placed absolutely, tracks that are animated), custom
  properties, `calc()`, `@layer`, `@supports`, nesting, container queries, `:is()` / `:where()` / `:has()`,
  `@property`, rounded corners, outlines, box and text shadows, all gradient kinds, layered backgrounds,
  opacity, masks, 2D transforms, filters, `backdrop-filter`, blend modes, web fonts,
  `:hover` / `:focus` / `:active`, `clip` and `clip-path: inset()`, sticky positioning, `line-clamp`,
  `text-overflow`, `display: contents`, logical properties, counters, quotation marks, pictures as
  generated content, `::marker`, `::placeholder`, `::first-letter`, `::first-line`, `:visited` (a site sees
  as visited only its own pages and what was gone to from them).
- Transitions, `@keyframes` and `element.animate()`; multi-column layout; `@media` rules, `media`
  attributes and `matchMedia` follow the window as its size changes.
- Boxes that scroll by themselves (`src/scroll.rs`): by the wheel, by their bars and by scripts, with sticky
  boxes in them, and lists that show several rows.
- Styles for scripts are computed on demand and redone only where a change can reach.
- Properties that few boxes have are kept apart (`src/rare.rs`: a table with a row for each), so that they take
  eight bytes of a box's style. Done for real: `object-position`, `image-rendering`, backgrounds that are spaced,
  rounded, blended and scrolled along, corners longer than high, borders of every style around them, `contain`,
  `content-visibility: hidden`, `isolation` and `will-change`, `resize` with its handle, dark pages with
  `color-scheme`, `accent-color`, `caret-color`, `scrollbar-color`, `min()`, `max()` and `clamp()` with percentages.

| # | Task | Size |
|---|---|:---:|
| 3.25 | Flexbox: `flex-wrap: balance` and `flex-line-count`, `height: stretch`, `contain: strict`, `calc-size()`, baselines of fieldsets, tables and columns | M |
| 3.26 | Layout for scripts redone only where a change can reach (now the whole page) | L |
| 3.27 | `::first-line` backgrounds and `text-transform`; visits kept from one run to the next | S |
| 3.28 | `@counter-style`, `list-style-image`, the size of pictures in content before the first drawing | M |
| 3.29 | Transforms with real depth, and `perspective` | L |
| 3.30 | Grid: baselines of tables, columns and fieldsets as items, limits in percent for `auto-fill` in a grid as wide as its content, `contain` on a subgrid | S |
| 3.31 | `clip-path` shapes other than `inset()`; `border-image`; several mask layers | M |
| 3.73 | Properties that are still unknown, so that `@supports` says no: `unicode-bidi`, `orphans` and `widows`, `column-fill`, `line-break`, `hyphens: auto`, `text-wrap: balance`, `text-justify`, `text-emphasis`, strings in `text-overflow`, `text-indent: hanging`, `box-decoration-break`, `scrollbar-gutter`, `overflow-anchor`, `touch-action`, `scroll-behavior`, `field-sizing`, `image-orientation`, `print-color-adjust`, `forced-color-adjust`, `zoom`, `mask-size` and the like; a row in `src/rare.rs` is all that reading one takes. Besides: pictures as cursors, disabled controls on dark pages, `content-visibility: auto` leaving out what is far away, declarations told back in Chrome's words by `element.style`. `src/testpages/cssprops.html` holds what is computed against Chrome, and names what differs | M |
| 3.32 | Animations: custom properties, `@starting-style`, `animation-composition`, `getAnimations()` for CSS animations, `getComputedStyle` part way through | M |
| 3.33 | Scroll-driven animations | M |
| 3.34 | Columns: a box cut in two has its border and background in both, `column-fill`, `widows` and `orphans`, deeper spanning boxes | M |
| 3.36 | Conditions on `@import`, and fonts and keyframes inside `@media`, that follow the window | S |
| 3.37 | Print styles and the layout of pages | L |
| 3.71 | Scrolling in boxes: by the keys, smoothly, `scroll-snap`, `overscroll-behavior`, `scroll-margin` and `scroll-padding`, sticky boxes in lines of text, `scrollTop` of a `<textarea>`; `overflow: hidden` on the page holds the window still | M |
| 3.72 | The window scrolled sideways, by the user and by scripts, where a page is wider than it | M |
| 3.66 | `writing-mode`: text and boxes from top to bottom, flex containers and grids among them | XL |

### Text

Done: find in page (`Ctrl+F`, `src/find.rs`, `src/shell/findbar.rs`: every place is marked, in the page and
along its scroll bar, whatever its case and accents and across elements, in text fields, in frames of any
origin, and in a closed `<details>` or `hidden=until-found`, which opens; match case, whole words, `Enter`
and `Shift+Enter` from one to the next, beginning with what is selected, which the last place is when the
bar closes); picking text (`src/select.rs`, `src/picking.rs`) with the mouse (a drag, by words after two
presses and by blocks after three, past the edges of what scrolls) and with Shift and the keys, in frames too;
`getSelection()` with everything it can do and the events for it, one selection for scripts and the user;
`user-select`, `::selection`; copying (`src/clip.rs`) as text and HTML, `copy`, `cut` and `paste` with their
`clipboardData`, `execCommand('copy')`, `navigator.clipboard`, `window.find`. Colour fonts (COLR 0 and 1, CBDT and `sbix`: `src/colour.rs`) in pages, drawings and on
canvases, with an emoji of several characters as one for the caret and for deleting; the features of fonts
(`font-feature-settings`, `font-variant-*`, `font-kerning`: `src/look.rs`, `src/shape.rs`), kerning and common
ligatures among them; `font-display`, `FontFace` and `document.fonts`. Lines end within words as in
Chrome (`src/breaks.rs`): `word-break`, `overflow-wrap`, `<wbr>`, soft hyphens, Chinese, Japanese and Korean. Lines
under, over and through text with a style, colour, thickness and place of their own, which leave out the
letters that reach through them; `tab-size`, `white-space: break-spaces`, `text-wrap-mode`, `text-align: justify`
and `text-align-last`, `hyphens: none`, `hyphenate-character`, outlined letters.

| # | Task | Size |
|---|---|:---:|
| 3.68 | Fonts, what is left: `palette-mix()`, the number `font-size-adjust: from-font` comes to as a computed value, `ex` and `ch` by the font's own measures, changing a `FontFace` that a style sheet made | S |
| 3.69 | `opacity` and `background-clip: text` on inline boxes; `document.write` before `<body>` | S |
| 3.70 | Emoji, features and names of installed fonts checked on a Mac and on Linux with their own fonts | S |
| 3.41 | Shaping for complex scripts | XL |
| 3.42 | Bidirectional text, and logical properties that follow `direction` (blocks, lines and items do) | L |
| 3.43 | Hyphenation; justification quality | M |
| 3.44 | Dragging selected text out of the page and into fields; `::highlight()` and what `::target-text` marks; picking across the edge of a shadow tree as `getComposedRanges` has it | M |

### Graphics and media

Done:
- PNG, JPEG, WebP, GIF (moving ones play, as pictures and as backgrounds), SVG (inline and as images;
  shapes, dashes, joins, gradients, patterns, clipping, masks, markers, filters, text and text on a path, `<use>`,
  `<style>`, `<foreignObject>`, the animation elements, properties from style sheets, the script interfaces).
- `<picture>`, `srcset` and `sizes`.
- WebRTC data channels (`src/rtc/`, `src/webrtc.js`): `RTCPeerConnection` with offers, answers, candidates,
  restarts and statistics; STUN, ICE, DTLS 1.2 and SCTP written here. The page is told a made-up name and
  not the machine's address. `conformance/webrtc_interop.py` tries it against Chrome.
- Sound (`src/audio/`): out of the machine through WASAPI, CoreAudio and ALSA, which are opened when a page first
  plays; WAV, MP3, FLAC, Vorbis and Opus, in the files the web has them in; `<audio>` and `new Audio()` with
  controls (`src/media.js`).
- Web Audio (`src/audio.js`): every node, parameters and what is planned for them, `OfflineAudioContext`,
  `decodeAudioData`, `AudioWorklet` with processors on the thread of the sound. Nothing plays before the user has done
  something in the page.
- The microphone: `getUserMedia({ audio })` and `enumerateDevices`; each page asks anew, and a red sign shows in its tab
  while it is on.
- Canvas 2D (`src/canvas.rs` over `src/vector.rs`), `Path2D`, `OffscreenCanvas`, `createImageBitmap`,
  export as PNG, JPEG and WebP.
- PDF files (`src/pdf/`), in tabs and in frames: fonts, pictures, shadings, transparency and layers;
  files with a password; zoom, fit, going to a page, links and the outline; text that can be found,
  picked out and copied; filling in forms, and saving the file with or without what was filled in;
  notes and fields that bring no picture of themselves.
- Printing of PDF files (`src/print.rs`), by Ctrl+P: which pages, copies, size, layout, colour, both
  sides and paper, with the sheets shown beside; through GDI on Windows and CUPS on a Mac and Linux;
  or to a PDF file of the chosen pages.

| # | Task | Size |
|---|---|:---:|
| 3.45 | SVG, what is left: filters, clip paths and masks of a drawing on elements of HTML; `pauseAnimations` and `setCurrentTime`, `accumulate`, the values of animated attributes for scripts and the events of animations; positions and sizes given by attributes in computed styles; text that runs down or from the right | M |
| 3.46 | Moving WebP and PNG; ICO in pages | M |
| 3.47 | AVIF, which needs an AV1 decoder (shared with 3.54) | L |
| 3.48 | Video posters, choosing a source again on resize, `loading=lazy` | S |
| 3.49 | Canvas: `filter`, right-to-left text, web fonts only a canvas uses, drawing off the page's thread | M |
| 3.50 | WebGL and WebGL 2, through `wgpu` | XL |
| 3.51 | WebGPU | XL |
| 3.52 | `<audio>`, what is left: playing a file while it still comes (radio, long recordings), streams as `srcObject`, `captureStream()`, text tracks; AAC, which is left out because of its patents; trying the sound out by ear: no loudspeaker has been opened in testing, on Windows, a Mac or Linux | M |
| 3.53 | `<video>`: MP4 and WebM read, H.264 and VP9 decoded, sound and picture kept together, controls | XL |
| 3.54 | AV1 and the machine's own video decoders; Media Source Extensions, which most streaming sites need | XL |
| 3.55 | Web Audio and the microphone, what is left: echo cancelling, noise suppression and the other constraints, remembering what a site was allowed; measured ears in place of the worked-out ones for `HRTF`; where in its script a processor went wrong if what it threw is no `Error`; trying a real microphone on each system, which has not been done | M |
| 3.56 | WebRTC, beyond data channels: camera (capture on each system, asking the user), calls with the microphone and the sound out of 3.55, RTP, RTCP and SRTP, Opus, VP8 or H.264, an echo canceller; relays (TURN), IPv6, and announcing its made-up names on the network so that two that hide their addresses meet without a STUN server | XL |
| 3.57 | PDF viewer: the colour spaces a page names to stand for those of the device (`DefaultRGB` and its like), overprinting. Left out by decision: the file's own scripts are never run, so fields that are worked out or checked by them stay as they are; forms that are XFA only are not shown, and the viewer says that they need another program | S |
| 3.58 | Drawing by the GPU, smooth scrolling, and repainting only what changed | XL |

### Networking

Done:
- Cookies (`src/cookies.rs`), a disk cache kept apart per site (`src/cache.rs`), gzip, brotli and
  deflate, CORS with preflights, HTTPS upgrades on secure pages, HSTS, WebSocket (`src/socket.rs`),
  server-sent events (`src/events.rs`), subresource integrity.
- Content Security Policy (`src/csp.rs`), from headers and from `<meta>`: scripts, style sheets, pictures,
  connections, frames and `base-uri`; policies that only report; `securitypolicyviolation` events; a
  policy of its own for each document in a frame; fonts and workers.
- `--proxy=URL` (or `SWISH_PROXY`, `HTTPS_PROXY`, `ALL_PROXY`) sends requests through an HTTP proxy,
  except those to the machine itself; `--ca-file=FILE` (or `SWISH_CA_FILE`) adds the certificates of a
  PEM file to those trusted, for pages and for WebSockets.

| # | Task | Size |
|---|---|:---:|
| 3.59 | HTTP/2 | L |
| 3.60 | HTTP/3, over a QUIC of our own | XL |
| 3.61 | zstd; the full public suffix list; `SameSite=Strict` on links from another site; compressed WebSocket messages | M |
| 3.62 | Content Security Policy: `style` attributes, `form-action`, `object-src`, `media-src`, `sandbox`, `report-uri` and `report-to` | M |
| 3.63 | Certificate error pages, a way to look at a site's certificate, the HSTS preload list | M |
| 3.64 | Proxies: the system's settings, SOCKS, automatic configuration, WebSockets through one | M |
| 3.77 | A proper user agent, so that fewer sites answer 403. Decided by Mark on 2 January 2027: the usual names of Chrome with Swish at the end (`… AppleWebKit/537.36 (KHTML, like Gecko) Chrome/… Safari/537.36 Swish/0.1`), as Edge and Opera do, in place of `Gliss/0.1 Swish/0.1`. `navigator` and workers say the same, and `Sec-CH-UA` and `navigator.userAgentData` agree with it and name Swish. Measure before and after which popular sites refuse, and that none comes out worse for being sent Chrome's code | S |
| 3.65 | Device APIs (WebUSB, Web Serial, Web Bluetooth): last, and only behind a permission prompt | XL |

## 4. Browser features

Done:
- Pages drawn at the display's scale, page zoom (Ctrl and +, -, 0 or the wheel; `--zoom`; the address
  field shows the percentage, and a press on it goes back to the size that is set).
- A menu bar drawn by the window itself (`src/menu.rs` holds what is in it, `src/shell.rs` draws and
  answers it): File, Edit, View, History, Bookmarks, Help, by mouse or keyboard, each entry with its key,
  greyed when it cannot be chosen. Cut, copy, paste and select all act on what has the focus. Open file
  asks with the system's file chooser, by way of a helper program (PowerShell, `zenity` or `kdialog`,
  `osascript`). A menu for the place under the other mouse button, and one for the address field.
  Pages are sent `contextmenu` first and may keep it away, in frames of any origin too; with `Shift` it opens all the
  same, as in Firefox. `Shift+F10` and the Menu key open it at what is in hand. It saves links, pictures and the
  page's document where the user says, and opens and reloads frames (`src/interact/aside.rs`, `src/shell/context.rs`).
- Bookmarks (`src/places.rs`, `src/shell/bar.rs`): `Ctrl+D` or the ribbon opens a bubble to name one, file it
  or take it out; a bookmarks bar (`Ctrl+Shift+B`, and `F6` for the keys) and lists of folders, with dragging
  along the bar, into the lists and out of them, and of a link or the page's address to them, and a menu for each
  (cut, copy and paste too); `Ctrl+Shift+D` keeps every tab. `about:bookmarks` has the folders, searching,
  editing, dragging of one or several, sorting, undoing a delete, all of it from the keys as well, export to the
  usual HTML file, and import from one, chosen with the system's chooser, or from Chrome, Edge, Opera, Brave,
  Vivaldi, Chromium, Firefox and Safari on the same machine.
- Tags, and keywords (`w cats` in the address field fills in the `%s` of a bookmark's address), kept through import
  and export. Bookmarks that are scripts run in the page on show when the user chooses one from the bar or a list,
  and never in the browser's own pages or an extension's (`Page::run_mark`).
- A history by day (`about:history`, `Ctrl+H`) with searching, deleting one visit, those picked, a day or all,
  and "Clear browsing data" (`Ctrl+Shift+Delete`) since an hour, a day, a week, four weeks or ever.
- The address field is edited at any place, and offers open tabs, bookmarks and places gone to, by how often and
  how lately (`src/shell/omnibox.rs`).
- Windows and tabs are kept as they change, each window's in a file of its own in the profile (`src/shell/session.rs`,
  `src/places/session.rs`, `src/trail.rs`): where each tab has been, scrolling, zoom, `history.state` and what was
  typed, if it is no secret. After a crash the browser offers them again; the History menu has it go on where it was
  at every start; `Ctrl+Shift+T` and a list open closed tabs and windows again, also after a restart. Tabs brought
  back are loaded when they are first looked at. Nothing is kept of private windows.
- Both are in the profile, `bookmarks.json` and `history.log` (`src/places/store.rs`), shared safely by
  several windows; the `places.json` of before is brought in once and kept as `places.json.migrated`.
- Downloads: what a server calls an attachment, and what cannot be shown, is kept in the Downloads
  folder (`SWISH_DOWNLOADS` names another) under a name no file there has. The list is at
  `about:downloads` (`Ctrl+J`), in `downloads.json` in the profile.
- Private windows (`Ctrl+Shift+N` or `--private`: a browser of its own whose cookies, storage, databases
  and cache stay in memory and go when it closes) and new windows (`Ctrl+N`).
- Tracker blocking on by default (`src/trackers.rs`; `--allow-trackers` lets them be).
- Settings (`about:settings`, File, Settings or `Ctrl+,`): what Swish starts with, the bookmarks bar, the size of pages,
  whether they are asked for light or dark colours, where to search, trackers, JavaScript, a proxy and certificates to
  trust, with searching among them. All of them are in one table, `src/settings.rs`, and in `settings.json` in the profile;
  the command line goes before them for its run. `src/settings/page.rs` says how the page is kept from everybody else.
- Reader mode (`F9`, `src/reader.rs`).
- Sites kept as apps: the manifest (`src/manifest.rs`), `beforeinstallprompt`, asking the user, a window of the
  app's own (`--app=ADDRESS`), `about:apps`, and entries in the system's menu (`src/apps.rs`).
- Developer tools (`F12`, `src/devtools.rs`, `src/devtools/` and `src/shell/dev.rs`, `src/shell/dev/`): a console
  that completes what is typed, opens objects, filters and keeps its history; the document as a tree and its rules
  (inherited ones too), both changed in place; forced states; picking an element (`Ctrl+Shift+C`); the lines and gaps
  of grid and flex containers on the page; requests with headers, bodies, a waterfall and copying as `curl`; sources
  with colours and search; cookies, local and session storage, changed in place; the page in a window of another
  size; and what the page's thread was busy with, when and how long. `--dump-dom`, `--dump-network` and
  `--inspect=SELECTOR` print the same without a window.

| # | Task | Size |
|---|---|:---:|
| 4.2 | Menus: undo and redo, downloads | S |
| 4.4 | Bookmarks and history, what is left: the history of other browsers, separators, showing what a bookmarklet returns as a page, the list of the Back button after a long press | S |
| 4.5 | Downloads, what is left: saving a page with all that it brings in (its pictures, styles and scripts) | S |
| 4.6 | Session restore: going on by itself after the system was shut down, state of pages that JSON cannot hold | S |
| 4.8 | Tabs: dragging, pinning, searching; full screen | M |
| 4.9 | Printing web pages, `window.print()` and its events: pages laid out for paper (3.37) as a `Pages` of `src/print.rs`, which has the panel, the printers and the spooling; and writing them as PDF | L |
| 4.10 | Profiles | M |
| 4.11 | A password store, kept safe by the system, with filling in | L |
| 4.12 | Sync across devices, encrypted before it leaves the machine | XL |
| 4.13 | Trackers: a list that is kept up to date, a count of what was refused, a switch for one site | S |
| 4.14 | Reader mode: type and colours, articles over several pages | S |
| 4.15 | Developer tools: the console of workers; IndexedDB and the cache in Storage; WebSocket messages in Network; slowing the network down; setting out scripts that were squeezed; saving changed styles | M |
| 4.16 | Developer tools: a debugger with breakpoints and stepping (Brio needs a way to stop between statements, names for the variables its registers hold, and to stay out of machine code meanwhile; the page's thread must go on answering the window while it is stopped), and a profile by function | L |
| 4.17 | Installed web apps: entries tried on Linux and macOS, updating when the manifest does, cookies that end with the session, and registrations, shared live with the browser's windows, shortcuts, links opened in the app's window, badges, `navigator.share` | M |
| 4.25 | Notifications and push messages, which need a push service, their encryption (RFC 8291) and something that listens while no window is open | L |
| 4.18 | Casting to a television: a video or sound of the page | L |
| 4.19 | Casting: the Remote Playback API, and the Presentation API if it is worth having | M |
| 4.20 | Casting a tab or the whole screen. Needs 3.53 and 3.56 | XL |
| 4.21 | An accessibility tree with the screen readers of each system; the keyboard in pages and menus | XL |
| 4.22 | Process isolation and sandboxing per site | XL |
| 4.23 | Auto-update | L |
| 4.24 | Signed installers for Windows, macOS and Linux | M |

Notes:
- **Casting (4.18 to 4.20).** Devices are found on the network (mDNS), the user chooses one, and it is given
  the media's address, which it fetches and plays by itself; play, pause, seek, volume and stop from the
  browser. This does not wait for `<video>` to play here. The network is searched only when the user asks
  to cast, and no page is told which devices are there. To find out first: what the protocol and Google's
  terms allow a browser that is not Google's.
- **Auto-update (4.23).** Check for a new release in the background, download only what changed, verify its
  signature against a key built into the browser, and swap it in at the next start with the tabs
  restored. Keep the previous version to roll back to if the new one fails to start. Needs release
  builds published by CI with a signed manifest, stable and preview channels, a setting to turn it off,
  and the current version and update state shown on an about page. Linux packages leave updating to the
  package manager.

## 5. Benchmarks and conformance tracking

Running in CI now: launch-to-pixels on 14 pages, start-up to a window, peak memory, install size, process
count, CPU time, first-run disk use; Acid1 to Acid3; HTML5test; CSS3 Test; Octane 2.0; Speedometer 3.1;
JetStream 3; MotionMark 1.3.2; Kraken; ARES-6; BrowserAudit; badssl.com; the hundred most popular sites
visited in a row; fixed subsets of Web Platform Tests for DOM, CSS, CSP, IndexedDB and WebRTC; CodSpeed
for the parts of Gliss and Brio.

| # | Task | Size |
|---|---|:---:|
| 5.1 | A score of our own in Kraken and badssl.com; in MotionMark, which needs frames that are drawn; in JetStream, which needs 3.13 | M |
| 5.2 | A WebGL conformance subset. Needs 3.50 | S |
| 5.3 | The ECMAScript compatibility tables | S |
| 5.4 | Larger Web Platform Test subsets for each area, held against the results published on wpt.fyi | M |
| 5.5 | Scrolling and interaction latency; energy use | M |
| 5.6 | Results kept over time, so that a regression shows as a trend | S |

## 6. Housekeeping

Each new part comes with its tests; that is in its size.

| # | Task | Size |
|---|---|:---:|
| 6.1 | The engine moved into a crate of its own, `gliss/` | M |
| 6.2 | Fuzzing for the HTML, CSS and XML parsers, and for Brio | M |
| 6.3 | `layout.rs`, `css.rs` and `dom.js` split as they grow | M |
| 6.4 | The script binding layer documented, so that a second JavaScript engine could plug in | S |
