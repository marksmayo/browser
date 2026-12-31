# Roadmap

What is still to do, in rough priority order inside each section. The medal table in the
README is the scoreboard: every item here should end up moving an event there.

Status words: **done** (shipped and tested), **partial** (works for common cases, gaps listed),
**not started**.

## 1. Targets we have committed to

| Target | Status | What is left |
|---|---|---|
| Acid1 | partial: about 99% pixel match with Chrome | Remaining difference is text anti-aliasing; check sub-pixel glyph positioning |
| Acid2 | partial: about 99.9% pixel match | Same as Acid1 |
| Acid3 | 99/100 on the score; 100 until `f793831` | The lost point is test 35, which wants the root element not to match `:first-child` (Selectors 3). Selectors 4 and the Web Platform Tests want it to match, and Chrome, Edge and Firefox fail test 35 the same way. The final render is not right yet: an `<object>` holding an HTML page shows its fallback, and the text of the `:visited` link shows |
| HTML5test | 321 of 555 | Almost everything below feeds this: media, input types, service workers, WebRTC, WebGL |
| Medal table | Fourth of four | Every feature event where we hold silver or nothing is listed in section 3 or 4; the measured events with no result (CSS3 Test, Octane, Speedometer, the WebRTC subset) need the pages to run to completion in our engine first |
| Fastest of the four | Ahead on launch, memory and install size | Keep it true as features land; JavaScript computation is behind (no JIT) |

## 2. Extensions (Chrome and Firefox)

Goal: install and run both Chrome extensions (`.crx`, Manifest V3) and Firefox add-ons (`.xpi`),
which share the WebExtensions model. Steps 1 to 3 are in (see `src/ext.rs` and
`examples/extensions/reading-mode`); the rest is not started.

1. **Package loading: done.** Unpacks `.crx` (version 2 and 3 headers), `.xpi`, `.zip` and
   unpacked folders; reads `manifest.json` (Manifest V2 and V3, comments, `__MSG_` names,
   Firefox's `browser_specific_settings`). Left: checking package signatures.
2. **Extension store on disk: partial.** Profile folder with `--install-extension`,
   `--remove-extension`, `--list-extensions`, `--load-extension`, and a read-only
   `about:extensions`. Left: enable/disable, and adding or removing from that page.
3. **Content scripts: partial.** Match patterns, `exclude_matches`, injected CSS, `document_start`
   versus later, and `chrome.*` / `browser.*` with `storage` (kept on disk), `i18n`, `runtime.getURL`
   and `getManifest`. Left: a truly isolated world (declarations are private, but the global
   object is shared with the page), `document_start` before the document is parsed, `all_frames`,
   `include_globs`, and `runtime.sendMessage` reaching a background context.
4. **Background context.** Service worker (Chrome MV3) and event page or background scripts
   (Firefox, MV2), each in its own JavaScript context with its own lifetime.
5. **API surface, both namespaces.** `chrome.*` with callbacks and promises, and `browser.*` with
   promises. First set: `runtime` (messaging, `getURL`, `onInstalled`), `storage` (local, sync as
   local), `tabs`, `scripting`, `action` / `browserAction`, `alarms`, `i18n`, `permissions`.
6. **Request control.** `declarativeNetRequest` (Chrome) and blocking `webRequest` (Firefox), so
   content blockers work. Needs a hook in the network layer.
7. **Extension UI.** Toolbar buttons, popups, options pages, context-menu entries, badges.
8. **Permissions and safety.** Install-time prompt listing what the extension asks for, host
   permission checks on every API call, `web_accessible_resources`, content security policy for
   extension pages.
9. **Later.** `cookies`, `downloads`, `history`, `bookmarks`, `commands`, `sidePanel` / `sidebarAction`,
   native messaging, `devtools`. Installing straight from the Chrome Web Store and
   addons.mozilla.org (signature checks, update manifests).

Test plan: a small set of real extensions as fixtures (a content blocker, a dark-mode styler, a
password-manager content script) plus per-API unit tests.

## 3. Engine

### JavaScript and DOM
- Each tab's page runs on its own thread, so the window never waits for a page. Left: stopping a
  load that is under way (a new address waits for the running script to finish), touch and
  drag events. Done: `wheel` events, which a page can cancel to keep the window from scrolling.
- Done: requests by scripts, added scripts and added images load while the page goes on. Left: a
  module's imports are fetched one after another, on the page's thread; response bodies that arrive in
  pieces (`Response.body` is a stream, but only starts when all is there).
- Wrapper objects and removed nodes are never freed: add collection for both.
- Live collections recompute on any tree change: cache per collection and invalidate narrowly.
- **Brio, our own JavaScript engine** (`brio/`), runs all scripts. The README shows where it stands among
  the engines of [zoo.js.org](https://zoo.js.org/), by the tests of
  [javascript-zoo](https://github.com/ivankra/javascript-zoo), measured by CI. Left: cheaper calls and
  property access; `Intl` in the engine; proper tail calls; the proposals next in line (decorators,
  `using`, async iterator helpers); a run of test262.
- Done: ES modules, dynamic `import()`, import maps, `defer` and ordered added scripts. Left:
  `async` scripts in markup run after the page is read, CSS modules, top-level `await` across a
  timer in a module graph audit.
- Done: `fetch`, `URL`, `FormData`, `MutationObserver`, `ResizeObserver`, `IntersectionObserver`,
  `PerformanceObserver`, storage, History API, custom elements, `Intl` (English only),
  `BroadcastChannel`, cookies, WebSocket, `EventSource`. shadow DOM with slots, parts and
  constructed style sheets. Web Workers on threads of their own
  (ports, nested workers, modules, `importScripts`), `blob:` addresses, streams and compression.
  IndexedDB (`src/idb.rs`, `src/idb.js`), kept in a log file per database and shared by tabs and workers.
  `ElementInternals` (form values, validity, labels, the form callbacks, states for `:state()`).
  Missing: shared and service workers,
  `Intl` for other locales, dialogs for `alert` / `confirm` / `prompt`.
- WebAssembly: an interpreter of our own in Brio, behind a `WebAssembly` object.
- A JIT compiler is a medal-table event we do not plan to win soon; see Speed above.
- Frames: done are a world of its own for each frame of the page's origin (globals, modules, timers,
  location, history, messages), drawn and clickable, with links that go where their target says.
  A frame of another origin is a page of its own (`src/apart.rs`): its own tree, script engine and
  thread, as a tab has, sharing with the page around it only pictures, input and messages
  (`postMessage` both ways, with the sender's origin and the origin it is meant for). It scrolls,
  takes clicks and typing, follows its links, may refuse to be framed (`X-Frame-Options`,
  `frame-ancestors`), and sends the page around it elsewhere only after the user acted on it.
  Left: scrolling and typing inside a frame of the page's own origin; for frames of other origins,
  `sandbox` beyond what it says of scripts and of sending the page elsewhere (a frame that may not
  run scripts as its own origin stays empty), `allow` and other permission policies, storage kept
  apart by the site of the outermost page (cookies are: `SameSite` holds there), `window.frames[n]`
  and `length` of such a window, the history of a frame, finding text and the menu of the other
  button in one, a see-through background, and `<frameset>`.
- Forms (`src/interact.rs`): done are typing, selection, clipboard, undo, lists, focus by mouse and
  Tab, validation, and sending by GET and POST. Left: `contenteditable`, date, colour and file
  pickers, input methods for composed text, messages for invalid fields, a blinking caret.

### HTML
- Done: the HTML5 tree builder mends what is badly nested (the adoption agency, foster parenting,
  elements that end their own kind); the full table of named character references.
  Left: `<script>` that blocks the parser mid-document, `<frameset>` in place of a body.
- Incremental parsing and rendering while the page downloads.
- Encodings beyond UTF-8 and Latin-1.
- XML: entities declared in a DTD, XSLT.

### CSS and layout
- Done: flexbox, tables (`src/table.rs`: automatic and fixed layout, shared
  borders, captions, column and row groups), grid (`src/grid.rs`: named lines and areas, `minmax()`, `auto-fit`, dense packing), custom properties,
  `calc()`, `@layer`, `@supports`, nesting, container queries, `:is()` / `:where()` / `:has()`,
  `@property`, rounded corners, outlines, box shadows, all gradient kinds, layered backgrounds,
  opacity, masks, 2D transforms, filters, `backdrop-filter`, blend modes, web fonts,
  `:hover` / `:focus` / `:active`, `clip` and `clip-path: inset()`,
  sticky positioning, `line-clamp`, `text-overflow`, `display: contents`, logical properties,
  counters (`counter-reset`, `counter-increment`, `counter-set`, `counter()` and `counters()` in
  generated content, the `list-item` counter of lists), quotation marks and the `quotes` property,
  pictures as generated content (`content: url()`), `::marker`, `::placeholder`, `::first-letter`,
  `::first-line`, `:visited` (a site sees as visited only its own pages and what was gone to from them).
- Styles for scripts are computed on demand and redone only where a change can reach. Left: the
  same for layout (a script that asks for a rectangle still lays the whole page out).
- Backgrounds and `text-transform` of `::first-line`; visits kept from one run to the next.
- Generated content: `@counter-style`, pictures as markers (`list-style-image`), pictures in content
  when a script asks for a size before the page is first drawn.
- Transforms with real depth: 3D ones are flattened, with no `perspective`.
- Grid: rows of a subgrid (its columns work), items aligned to the last baseline.
- `clip-path` shapes other than `inset()`; `border-image`; several mask layers.
- Done: transitions, `@keyframes` and `element.animate()`. Left: transitions of custom properties,
  `@starting-style`, `animation-composition`, scroll-driven animations, `getAnimations()` for CSS
  animations, and `getComputedStyle` part way through one (it gives the end state).
- Done: multi-column layout (`columns`, `column-count`, `column-width`, the gap and the rule between,
  columns of even height, `column-span: all`, `break-inside: avoid`, breaks asked for before and after).
  Left: a box cut between two columns has its border and background in the first only;
  `column-fill`, `widows` and `orphans`; a spanning box deeper than a child.
- `overflow: scroll` with real scrolling boxes.
- Done: `@media` rules, `media` attributes and `matchMedia` follow the window as its size changes.
  Left: conditions on `@import`, and fonts and keyframes inside `@media`, are settled when the sheet is
  read; print styles.

### Text
- Done: colour fonts (COLR 0 and 1, CBDT and `sbix`: `src/colour.rs`) in pages, drawings and on canvases,
  with an emoji of several characters as one for the caret and for deleting; the features of fonts
  (`font-feature-settings`, `font-variant-*`, `font-kerning`: `src/look.rs`, `src/shape.rs`), kerning and
  common ligatures among them; `font-display`, `FontFace` and `document.fonts`.
  Left: `font-palette`, SVG glyphs, `@font-feature-values`, `font-synthesis`, and accents placed by the font
  (all but those of emoji stand where their own glyph puts them).
- Shaping for complex scripts, bidirectional text, hyphenation, justification quality.
- Done: find in page (`Ctrl+F`: every place is marked, whatever its case and across elements and line
  ends; `Enter` and `Shift+Enter` go from one to the next); picking text out of the page with the
  mouse (a drag, two presses for a word, three for a paragraph, Shift to pick up to a press, `Ctrl+A`
  for all) and copying it with `Ctrl+C`. Left: finding and picking in frames and in text fields;
  `getSelection()` does not tell scripts what the user picked; `user-select`; `::selection`.

### Graphics and media
- Done: PNG, JPEG, WebP, GIF (moving ones play, as pictures and as backgrounds), SVG (inline and as images; shapes, dashes, joins,
  gradients, patterns, clipping, masks, text, `<use>`, `<style>`). Left: moving WebP and PNG, AVIF, ICO;
  favicons in tabs; SVG filters, markers and text on a path, its stroke, clip and text properties
  from style sheets, and SVG elements in the script API.
- Done: `<picture>`, `srcset` and `sizes`. Left: video posters drawn, choosing again on resize,
  `loading=lazy`.
- Done: canvas 2D (`src/canvas.rs` over `src/vector.rs`), `Path2D`, `OffscreenCanvas`,
  `createImageBitmap`, export as PNG, JPEG and WebP. Left: `filter`, right-to-left text, web
  fonts only a canvas uses, drawing off the page's thread, then WebGL (through `wgpu`) and WebGPU.
- `<audio>` and `<video>` playback, Web Audio, WebRTC.
- Built-in PDF viewer.
- GPU compositing and smooth scrolling; damage tracking so only changed areas repaint.

### Networking
- Done: cookies (`src/cookies.rs`), a disk cache kept apart per site (`src/cache.rs`), gzip, brotli
  and deflate, CORS with preflights, HTTPS upgrades on secure pages, HSTS, WebSocket
  (`src/socket.rs`), server-sent events (`src/events.rs`: read as they come, asked for again when the
  stream breaks off). Left: HTTP/2, then HTTP/3; zstd; the full public suffix list; `SameSite=Strict`
  on links followed from another site; compressed WebSocket messages.
- Done: subresource integrity (`integrity` on scripts and style sheets, and as an option of `fetch`).
- Done: Content Security Policy (`src/csp.rs`), from the response's headers and from `<meta>`: scripts
  (addresses, nonces, hashes, `'strict-dynamic'`, handlers written as attributes, `eval`), style sheets,
  pictures and `fetch`/`XMLHttpRequest`; policies that only report; `securitypolicyviolation` events.
  Left: `style` attributes, fonts, media, frames, workers and sockets; `report-uri`/`report-to`;
  `frame-ancestors`, `sandbox`, `form-action`, `base-uri`; the policies of documents in frames.
  Left: the HSTS preload list, certificate error pages.
- Done: `--proxy=URL` (or `SWISH_PROXY`, `HTTPS_PROXY`, `ALL_PROXY`) sends requests through an HTTP
  proxy, except those to the machine itself; `--ca-file=FILE` (or `SWISH_CA_FILE`) adds the
  certificates of a PEM file to those trusted, for pages and for WebSockets.
  Left: a settings page, the system's own proxy settings, SOCKS, proxy auto-configuration, WebSockets
  through the proxy, a way to look at a site's certificate.
- Device APIs (WebUSB, Web Serial, Web Bluetooth): last, and only behind a permission prompt.

## 4. Browser features
- Done: pages drawn at the display's scale, page zoom (Ctrl and +, -, 0 or the wheel; `--zoom`; the
  address field shows the percentage, and a press on it goes back to 100%).
- Done: a menu bar drawn by the window itself (`src/menu.rs` holds what is in it, `src/shell.rs`
  draws and answers it): File, Edit, View, History, Bookmarks, Help, by mouse or keyboard (`Alt`,
  `F10`, `Alt` and a letter, arrows, `Enter`, `Esc`), each entry with its key, greyed when it cannot
  be chosen; entries and keys end in the same function. Cut, copy, paste and select all act on what
  has the focus: a field of the page, the text picked out of it, the address field or the find bar.
  Open file asks with the system's file chooser, by way of a helper program (PowerShell, `zenity` or
  `kdialog`, `osascript`), there being no toolkit to ask with.
  Left: the address field and the find bar are still edited only at their end (no caret, no partial
  selection); submenus, a recently-closed list and the bookmarks themselves in the menus; undo and
  redo entries; menus are not read out to screen readers.
- Done: a menu for the place under the other mouse button: back, forward, reload, select all, copy
  when something is selected, cut and paste in a field, open or copy the link there; and one for
  the address field. Left: scripts are not sent `contextmenu` (so pages cannot replace it); nothing
  for images, frames or saving; no key for it.
- Done: bookmarks (`Ctrl+D` or the ribbon in the address field; `about:bookmarks`) and a history that
  is kept (`about:history`, `Ctrl+H`; `Ctrl+Shift+Delete` forgets it), both in `places.json` in the
  profile; a typed address is finished with the place gone to most that begins so.
  Left: folders and a bar for bookmarks, searching the history, importing from other browsers.
- Done: downloads. What a server calls an attachment, and what cannot be shown (archives, programs,
  documents, sound and film), is kept in the Downloads folder (`SWISH_DOWNLOADS` names another) under
  a name no file there has; the page on show stays, and the window says what was kept. Links marked
  `download` keep what they point at when it is the page's own, a `blob:` or `data:`. The list is at
  `about:downloads` (`Ctrl+J`), in `downloads.json` in the profile. A picture gone to by itself is
  shown in a page made for it.
  Left: progress, pausing and files over 64 MB (a file is fetched whole before it is written); a menu
  entry, "Save page" and "Save link"; asking where to keep a file; opening the folder.
- Session restore, settings page.
- Drag and drop of tabs, pinned tabs, tab search, full screen, print to PDF.
- Done: private windows (`Ctrl+Shift+N` or `--private`: a browser of its own whose cookies, storage,
  databases and cache stay in memory and go when it closes) and new windows (`Ctrl+N`).
  Left: profiles; password store; sync across devices.
- Done: tracker blocking on by default (`src/trackers.rs`: a page is refused what it would bring in
  from the hosts known to follow people from site to site; `--allow-trackers` lets them be).
  Left: a list that is kept up to date, a count of what was refused, a switch for one site.
- Done: reader mode (`F9`, `src/reader.rs`: the element whose paragraphs say most is shown by itself,
  without scripts, set to be read; `F9` again shows the whole page). Left: a choice of type and
  colours, articles over several pages.
- Installable web apps (needs service workers and a manifest reader).
- Done: developer tools (`F12`, `src/devtools.rs` and `src/shell/dev.rs`: a panel under the page with a
  console that shows what the page logs and what goes wrong in its scripts, with file and line, and
  works out what is typed into it in the page; the document as a tree, with the rules that speak of
  the chosen element, its computed style and its box, which is marked on the page, and `Ctrl+Shift+C`
  to pick an element out of the page; the requests of the page with their headers; the text of its
  scripts and sheets; its cookies and local storage. `--dump-dom`, `--dump-network` and
  `--inspect=SELECTOR` print the same without a window). Left: changing styles, attributes and text
  from the tools, a debugger with breakpoints, a profiler, request and response bodies and a timeline
  of the requests, inherited rules and the browser's own sheet among the rules, the console of
  workers, objects that open in the console, completion as one types.
- Casting to a television (Chromecast and what else speaks Google Cast), in three steps:
  1. A video or sound of the page: find devices on the network (mDNS), let the user choose one, and
     give it the media's address, which it fetches and plays by itself. Play, pause, seek, volume and
     stop from the browser. This does not wait for `<video>` to play here.
  2. The scripts of pages: the Remote Playback API, and the Presentation API if it is worth having.
  3. A tab or the whole screen: needs a video encoder and a stream to the device, so it comes after
     `<video>` and WebRTC.
  The network is searched only when the user asks to cast, and no page is told which devices are there.
  To find out first: what the protocol and Google's terms allow a browser that is not Google's.
- Accessibility tree with platform screen-reader support; keyboard navigation of pages.
- Process isolation and sandboxing per site.
- **Auto-update.** Check for a new release in the background, download only what changed, verify its
  signature against a key built into the browser, and swap it in at the next start with the tabs
  restored. Keep the previous version to roll back to if the new one fails to start. Needs release
  builds published by CI with a signed manifest, stable and preview channels, a setting to turn it off,
  and the current version and update state shown on an about page. Linux packages leave updating to the
  package manager.
- Signed installers for Windows, macOS and Linux.

## 5. Benchmarks and conformance tracking
- Running in CI now: launch-to-pixels on 14 pages, peak memory, install size, process count, CPU
  time, first-run disk use; Acid1 to Acid3; HTML5test; CSS3 Test; Octane 2.0; Speedometer 3.1;
  JetStream 3; MotionMark 1.3.2; BrowserAudit; the hundred most popular sites visited in a row (weekly);
  fixed subsets of Web Platform Tests for DOM and WebRTC.
- A score of our own needs, for MotionMark, frames that are drawn; for JetStream 3, WebAssembly.
- To add: a WebGL
  conformance subset (Khronos suite with `include=`), the ECMAScript compatibility tables,
  test262 run against the engine directly, larger Web Platform Test subsets per area (CSS,
  HTML, fetch), scrolling and interaction latency once the window runs scripts, energy use.
- Compare against published Web Platform Test results (wpt.fyi) instead of re-running the three
  large browsers for every area.
- Track results over time (a history file per run) so regressions show up as a trend, not a diff.

## 6. Housekeeping
- Unit tests for each new subsystem; fuzzing for the HTML, CSS and XML parsers.
- Split `layout.rs`, `css.rs` and `dom.js` as they grow.
- Document the script binding layer so a second JavaScript engine could plug in.
