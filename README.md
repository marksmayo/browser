# <img src="docs/logos/ours.png" width="40" alt=""> Swish

<!-- badges:start -->
[![CI](https://github.com/marksmayo/browser/actions/workflows/ci.yml/badge.svg)](https://github.com/marksmayo/browser/actions/workflows/ci.yml)
[![CodSpeed](https://img.shields.io/endpoint?url=https://codspeed.io/badge.json)](https://app.codspeed.io/marksmayo/browser?utm_source=badge)
[![license: MIT](https://img.shields.io/badge/license-MIT-blue)](LICENSE)
[![platforms: Windows | macOS | Linux](https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux-555)](https://github.com/marksmayo/browser/actions/workflows/ci.yml)
[![Last commit](https://img.shields.io/github/last-commit/marksmayo/browser)](https://github.com/marksmayo/browser/commits/main)
[![coverage: 92%](https://img.shields.io/badge/coverage-92%25-brightgreen)](#results)
[![install size: 12.2 MB](https://img.shields.io/badge/install%20size-12.2%20MB-informational)](#rank-size)

**Gliss**, the rendering engine<br>
[![Gliss: from scratch](https://img.shields.io/badge/Gliss-from%20scratch-6a4be0)](ROADMAP.md)
[![Acid1: pass](https://img.shields.io/badge/Acid1-pass-brightgreen)](#rank-acid1)
[![Acid2: pass](https://img.shields.io/badge/Acid2-pass-brightgreen)](#rank-acid2)
[![Acid3: #1, 99/100](https://img.shields.io/badge/Acid3-%231%2C%2099%2F100-yellowgreen)](#rank-acid3)
[![HTML5test: #6, 342/555](https://img.shields.io/badge/HTML5test-%236%2C%20342%2F555-yellow)](#rank-html5test)
[![CSS3 Test: #6, 39% (best: 73%)](https://img.shields.io/badge/CSS3%20Test-%236%2C%2039%25%20%28best%3A%2073%25%29-yellow)](#rank-css3test)
[![WPT DOM: #6, 12,039 (best: 13,763)](https://img.shields.io/badge/WPT%20DOM-%236%2C%2012%2C039%20%28best%3A%2013%2C763%29-yellowgreen)](#rank-wpt-dom)
[![WPT CSS: #4, 414 (best: 420)](https://img.shields.io/badge/WPT%20CSS-%234%2C%20414%20%28best%3A%20420%29-yellowgreen)](#rank-wpt-css)
[![WPT WebRTC: does not finish yet](https://img.shields.io/badge/WPT%20WebRTC-does%20not%20finish%20yet-lightgrey)](#rank-wpt-webrtc)
[![WPT CSP: #1, 15 (best: 15)](https://img.shields.io/badge/WPT%20CSP-%231%2C%2015%20%28best%3A%2015%29-brightgreen)](#rank-wpt-csp)
[![WPT IndexedDB: #6, 172 (best: 173)](https://img.shields.io/badge/WPT%20IndexedDB-%236%2C%20172%20%28best%3A%20173%29-yellowgreen)](#rank-wpt-idb)
[![BrowserAudit: #6, 349 (best: 402)](https://img.shields.io/badge/BrowserAudit-%236%2C%20349%20%28best%3A%20402%29-yellowgreen)](#rank-browseraudit)
[![badssl.com: does not finish yet](https://img.shields.io/badge/badssl.com-does%20not%20finish%20yet-lightgrey)](#rank-badssl)
[![Speedometer 3.1: #4, 2.56 (best: 26.2)](https://img.shields.io/badge/Speedometer%203.1-%234%2C%202.56%20%28best%3A%2026.2%29-orange)](#rank-speedometer)
[![MotionMark 1.3.2: does not finish yet](https://img.shields.io/badge/MotionMark%201.3.2-does%20not%20finish%20yet-lightgrey)](#rank-motionmark)

**Brio**, the JavaScript engine<br>
[![Brio: from scratch](https://img.shields.io/badge/Brio-from%20scratch-f2664f)](#brio-among-the-javascript-engines)
[![JetStream 3: does not finish yet](https://img.shields.io/badge/JetStream%203-does%20not%20finish%20yet-lightgrey)](#rank-jetstream)
[![Octane 2.0: #4, 4,124 (best: 50,802)](https://img.shields.io/badge/Octane%202.0-%234%2C%204%2C124%20%28best%3A%2050%2C802%29-orange)](#rank-octane)
[![Kraken 1.1: does not finish yet](https://img.shields.io/badge/Kraken%201.1-does%20not%20finish%20yet-lightgrey)](#rank-kraken)
[![ARES-6: #4, 79.2 ms (best: 9.35 ms)](https://img.shields.io/badge/ARES--6-%234%2C%2079.2%20ms%20%28best%3A%209.35%20ms%29-orange)](#rank-ares6)
[![JS engines zoo: #7, 4,031 (best: 47,285)](https://img.shields.io/badge/JS%20engines%20zoo-%237%2C%204%2C031%20%28best%3A%2047%2C285%29-orange)](#brio-among-the-javascript-engines)
[![ES1 to ES5: 100%](https://img.shields.io/badge/ES1%20to%20ES5-100%25-brightgreen)](#brio-among-the-javascript-engines)
[![ES6: 98.1%](https://img.shields.io/badge/ES6-98.1%25-yellowgreen)](#brio-among-the-javascript-engines)
[![ES2016+: 100%](https://img.shields.io/badge/ES2016%2B-100%25-brightgreen)](#brio-among-the-javascript-engines)

[![lines of code: 103,414](https://img.shields.io/badge/lines%20of%20code-103%2C414-informational)](https://github.com/marksmayo/browser)
[![Rust: 90,972](https://img.shields.io/badge/Rust-90%2C972-dea584?logo=rust&logoColor=white)](https://github.com/marksmayo/browser/search?l=Rust)
[![JavaScript: 9,610](https://img.shields.io/badge/JavaScript-9%2C610-f1e05a?logo=javascript&logoColor=white)](https://github.com/marksmayo/browser/search?l=JavaScript)
[![Python: 2,477](https://img.shields.io/badge/Python-2%2C477-3572a5?logo=python&logoColor=white)](https://github.com/marksmayo/browser/search?l=Python)
[![YAML: 352](https://img.shields.io/badge/YAML-352-cb171e?logo=yaml&logoColor=white)](https://github.com/marksmayo/browser/search?l=YAML)
[![CSS: 3](https://img.shields.io/badge/CSS-3-663399?logo=css&logoColor=white)](https://github.com/marksmayo/browser/search?l=CSS)
<!-- badges:end -->

Swish is a cross-platform web browser on **Gliss**, its own engine, written from scratch in Rust and built to be fast.
Its JavaScript engine, **Brio**, is written from scratch in Rust as well: see [how it does among the others](#brio-among-the-javascript-engines).

Nothing is borrowed from an existing engine: the HTML parser, CSS parser, selector matching, cascade,
layout (blocks, floats, inline text, tables, positioning) and the software rasteriser all live in this
repository. It runs on Windows, macOS and Linux as a single small executable.

<p align="center"><img src="docs/brand.jpg" width="760" alt="Swish, the browser; Gliss, the rendering and layout engine; Brio, the JavaScript engine"></p>

<!-- podium:start -->

## Podium

<p align="center"><img alt="1. Chrome, 54 gold; 2. Edge, 47 gold; 3. Opera, 46 gold; 4. Safari, 44 gold; 5. Swish, 41 gold; 6. Firefox, 41 gold" src="docs/podium.svg" width="860"></p>

| Place | Browser | 🥇 Gold | 🥈 Silver | 🥉 Bronze | Total |
|---:|---|---:|---:|---:|---:|
| 1 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 54 | 35 | 2 | 91 |
| 2 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 47 | 11 | 4 | 62 |
| 3 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 46 | 3 | 1 | 50 |
| 4 | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 44 | 2 | 0 | 46 |
| 5 | <img src="docs/logos/ours.png" width="20" alt=""> Swish | 41 | 26 | 2 | 69 |
| 6 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 41 | 11 | 34 | 86 |

Placings count the medals of every event on this page, ordered by golds, then silvers, then bronzes. Where they come from (🥇 / 🥈 / 🥉):

| Events | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | <img src="docs/logos/edge.png" width="20" alt=""> Edge | <img src="docs/logos/opera.png" width="20" alt=""> Opera | <img src="docs/logos/safari.png" width="20" alt=""> Safari | <img src="docs/logos/ours.png" width="20" alt=""> Swish | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox |
|---|:---:|:---:|:---:|:---:|:---:|:---:|
| Speed | 0 / 15 / 0 | 0 / 0 / 2 | 0 / 0 / 0 | 0 / 0 / 0 | 15 / 0 / 0 | 0 / 0 / 13 |
| Memory | 0 / 13 / 1 | 0 / 0 / 0 | 0 / 0 / 0 | 0 / 0 / 0 | 14 / 0 / 0 | 0 / 1 / 13 |
| Footprint | 0 / 2 / 1 | 0 / 0 / 1 | 0 / 0 / 1 | 0 / 0 / 0 | 4 / 0 / 0 | 0 / 2 / 1 |
| Popular sites | 1 / 0 / 0 | 0 / 1 / 0 | 0 / 0 / 0 | 2 / 0 / 0 | 0 / 0 / 2 | 0 / 2 / 1 |
| Conformance | 13 / 3 / 0 | 7 / 8 / 1 | 7 / 1 / 0 | 3 / 1 / 0 | 2 / 0 / 0 | 4 / 1 / 6 |
| Features | 40 / 2 / 0 | 40 / 2 / 0 | 39 / 2 / 0 | 39 / 1 / 0 | 6 / 26 / 0 | 37 / 5 / 0 |
| **All events** | **54 / 35 / 2** | **47 / 11 / 4** | **46 / 3 / 1** | **44 / 2 / 0** | **41 / 26 / 2** | **41 / 11 / 34** |

### Measured events

Ranked on results from the CI run (Linux, Windows, macOS; averaged where an event ran on more than one system). Lower is better for time, memory and size; higher is better for scores. In the conformance tests every browser with a score is ranked: a medal for the first three places, the place itself after that, and browsers with the same score share one. Popular sites and conformance run on Linux, but Safari only exists on a Mac, and it and Opera are run there: † marks a result that depends on the speed of that other machine, which is shown but earns no medal. Safari and Opera cannot be told to load a page and write a picture of it from the command line, which is how speed and memory are measured; Safari's engine is part of macOS, so its size cannot be told apart.

| Event | <img src="docs/logos/ours.png" width="20" alt=""> Swish | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | <img src="docs/logos/edge.png" width="20" alt=""> Edge | <img src="docs/logos/safari.png" width="20" alt=""> Safari | <img src="docs/logos/opera.png" width="20" alt=""> Opera |
|---|---:|---:|---:|---:|---:|---:|
| **Speed** | | | | | | |
| Start-up: launch to a window on the screen | 🥇 166 ms | 🥈 478 ms | 1377 ms | 🥉 562 ms | 2719 ms | 565 ms |
| Launch to pixels: blank page | 🥇 16 ms | 🥈 1094 ms | 🥉 1459 ms | 1672 ms | 10569 ms† | 1353 ms† |
| Launch to pixels: long article | 🥇 35 ms | 🥈 1466 ms | 🥉 1870 ms | 1915 ms | 10104 ms† | 1533 ms† |
| Launch to pixels: 1,500-row table | 🥇 74 ms | 🥈 1266 ms | 🥉 1696 ms | 2009 ms | 9801 ms† | 1743 ms† |
| Launch to pixels: 600 floats | 🥇 22 ms | 🥈 1181 ms | 🥉 1525 ms | 1727 ms | 9812 ms† | 1226 ms† |
| Launch to pixels: deeply nested boxes | 🥇 22 ms | 🥈 1071 ms | 🥉 1229 ms | 1926 ms | 10459 ms† | 1076 ms† |
| Launch to pixels: 55,000-node document | 🥇 121 ms | 🥈 1264 ms | 🥉 1804 ms | 1977 ms | 9786 ms† | 1511 ms† |
| Launch to pixels: 3,000 rows built by JavaScript | 🥇 132 ms | 🥈 1055 ms | 🥉 1495 ms | 1695 ms | 10378 ms† | 1272 ms† |
| Launch to pixels: 1,500 style rules on 4,000 elements | 🥇 123 ms | 🥈 1207 ms | 🥉 1542 ms | 2046 ms | 10060 ms† | 1501 ms† |
| Launch to pixels: 1,500 overlapping positioned boxes | 🥇 28 ms | 🥈 1200 ms | 1898 ms | 🥉 1836 ms | 9697 ms† | 1247 ms† |
| Launch to pixels: 18,000 inline spans and links | 🥇 99 ms | 🥈 1256 ms | 🥉 1658 ms | 1846 ms | 9858 ms† | 1478 ms† |
| Launch to pixels: 200 PNG images | 🥇 37 ms | 🥈 1251 ms | 🥉 1834 ms | 1874 ms | 10415 ms† | 1243 ms† |
| Launch to pixels: 1,200 form controls | 🥇 27 ms | 🥈 1084 ms | 🥉 1205 ms | 1598 ms | 9662 ms† | 1384 ms† |
| Launch to pixels: JavaScript computation (sieve, sort, strings, JSON) | 🥇 117 ms | 🥈 1134 ms | 🥉 1665 ms | 1925 ms | 10401 ms† | 1205 ms† |
| Launch to pixels: DOM queries and updates from JavaScript | 🥇 122 ms | 🥈 1155 ms | 🥉 1497 ms | 1787 ms | 9912 ms† | 1318 ms† |
| **Memory** | | | | | | |
| Peak memory: blank page | 🥇 9 MB | 🥈 163 MB | 🥉 209 MB | 235 MB | not measured | 222 MB† |
| Peak memory: long article | 🥇 24 MB | 🥈 183 MB | 🥉 201 MB | 255 MB | not measured | 235 MB† |
| Peak memory: 1,500-row table | 🥇 48 MB | 🥉 281 MB | 🥈 222 MB | 376 MB | not measured | 300 MB† |
| Peak memory: 600 floats | 🥇 20 MB | 🥈 177 MB | 🥉 230 MB | 251 MB | not measured | 230 MB† |
| Peak memory: deeply nested boxes | 🥇 20 MB | 🥈 181 MB | 🥉 228 MB | 254 MB | not measured | 228 MB† |
| Peak memory: 55,000-node document | 🥇 100 MB | 🥈 245 MB | 🥉 271 MB | 322 MB | not measured | 278 MB† |
| Peak memory: 3,000 rows built by JavaScript | 🥇 66 MB | 🥈 212 MB | 🥉 223 MB | 290 MB | not measured | 257 MB† |
| Peak memory: 1,500 style rules on 4,000 elements | 🥇 54 MB | 🥈 213 MB | 🥉 230 MB | 286 MB | not measured | 251 MB† |
| Peak memory: 1,500 overlapping positioned boxes | 🥇 17 MB | 🥈 187 MB | 🥉 216 MB | 258 MB | not measured | 235 MB† |
| Peak memory: 18,000 inline spans and links | 🥇 77 MB | 🥈 227 MB | 🥉 236 MB | 303 MB | not measured | 268 MB† |
| Peak memory: 200 PNG images | 🥇 16 MB | 🥈 179 MB | 🥉 208 MB | 254 MB | not measured | 231 MB† |
| Peak memory: 1,200 form controls | 🥇 20 MB | 🥈 186 MB | 🥉 229 MB | 264 MB | not measured | 247 MB† |
| Peak memory: JavaScript computation (sieve, sort, strings, JSON) | 🥇 33 MB | 🥈 171 MB | 🥉 209 MB | 248 MB | not measured | 230 MB† |
| Peak memory: DOM queries and updates from JavaScript | 🥇 41 MB | 🥈 191 MB | 🥉 222 MB | 266 MB | not measured | 239 MB† |
| **Footprint** | | | | | | |
| Install size | 🥇 12.2 MB | 579.4 MB | 🥈 401.7 MB | 938.0 MB | not measured | 🥉 479.0 MB |
| Processes started to show one page | 🥇 1 | 🥉 12 | 🥈 6 | 15 | 4† | 10† |
| CPU time to show the 55,000-node document | 🥇 109 ms | 🥈 1898 ms | 🥉 2454 ms | 2760 ms | 73957 ms† | 2466 ms† |
| Disk written by a first run (new profile) | 🥇 0.0 MB | 🥈 2.9 MB | 15.6 MB | 🥉 5.6 MB | 0.0 MB† | 7.4 MB† |
| **Popular sites** | | | | | | |
| Sites loaded without an error (of the 100 most popular) | 🥉 79 | 70 | 🥈 86 | 70 | 🥇 100 | 71 |
| Most sites in a row without an error | 🥉 22 | 13 | 🥈 30 | 13 | 🥇 100 | 13 |
| Median time to load a site (64 that all of them loaded) | 2.9 s | 🥇 1.3 s | 🥉 1.4 s | 🥈 1.4 s | 0.0 s† | 1.4 s† |
| **Conformance** | | | | | | |
| Acid3 score (out of 100) | 🥇 99 | 🥈 96 | 🥈 96 | 🥈 96 | 🥈 96 | 🥈 96 |
| HTML5test score (out of 555) | 6th · 342 | 🥇 521 | 5th · 513 | 🥇 521 | 4th · 515 | 🥇 521 |
| CSS3 Test (percent of CSS features recognised) | 6th · 39% | 🥇 73% | 4th · 68% | 🥇 73% | 4th · 68% | 🥇 73% |
| Web Platform Tests: DOM subset (subtests passed) | 6th · 12039 | 🥇 13763 | 🥇 13763 | 🥇 13763 | 5th · 13616 | 🥇 13763 |
| Web Platform Tests: WebRTC subset (subtests passed) | no result | 🥈 220 | 🥇 265 | 🥈 220 | 5th · 192 | 4th · 204 |
| BrowserAudit (security tests passed) | 6th · 349 | 🥈 400 | 5th · 397 | 🥉 399 | 🥇 402 | 4th · 398 |
| Octane 2.0 JavaScript score | 4th · 4124 | 🥇 50802 | 🥉 34611 | 🥈 46083 | 62302† | 74221† |
| Speedometer 3.1 (runs per minute) | 4th · 2.6 | 🥇 26.2 | 🥉 17.7 | 🥈 20.5 | 15.4† | 23.0† |
| JetStream 3 (JavaScript and WebAssembly) | no result | 🥇 153.3 | 🥉 103.5 | 🥈 141.7 | 159.9† | 245.0† |
| MotionMark 1.3.2 (animation) | no result | 🥇 1197.0 | 🥉 731.7 | 🥈 1038.8 | no result | 436.1† |
| Kraken 1.1 (Mozilla's JavaScript suite) | no result | 🥇 438 ms | 🥉 574 ms | 🥈 444 ms | 543 ms† | 498 ms† |
| ARES-6 (newer JavaScript) | 4th · 79.2 ms | 🥇 9.3 ms | 🥉 15.4 ms | 🥈 10.0 ms | 13.6 ms† | 10.4 ms† |
| badssl.com (servers with good and bad security, treated as they should be) | no result | 🥇 37 | 4th · 29 | 🥇 37 | no result | 🥇 37 |
| Web Platform Tests: CSS subset (subtests passed) | 4th · 414 | 🥇 420 | 4th · 414 | 🥇 420 | 6th · 413 | 🥇 420 |
| Web Platform Tests: Content Security Policy subset (subtests passed) | 🥇 15 | 🥇 15 | 🥇 15 | 🥇 15 | 🥇 15 | 🥇 15 |
| Web Platform Tests: IndexedDB subset (subtests passed) | 6th · 172 | 🥇 173 | 🥇 173 | 🥇 173 | 🥇 173 | 🥇 173 |

### Popular sites

<picture><source media="(prefers-color-scheme: dark)" srcset="docs/sites-row-dark.svg"><img alt="Time gone by after each of the most popular sites, visited in a row, for each browser" src="docs/sites-row-light.svg"></picture>

<picture><source media="(prefers-color-scheme: dark)" srcset="docs/sites-within-dark.svg"><img alt="How many of the most popular sites each browser has loaded within a number of seconds" src="docs/sites-within-light.svg"></picture>

Each browser visits the sites of `bench/sites.txt` one after another in one session. A site has loaded without error if its server answered with a page rather than an error and something shows on it. These are live sites reached from a data centre, some of which turn robots away, so results move a little from run to run.

<details><summary>Sites that failed in Swish (21)</summary>

adobe.com (HTTP 403), epicgames.com (HTTP 403), chatgpt.com (crashed), reddit.com (HTTP 403), webex.com (HTTP 403), vk.com (crashed), ebay.com (HTTP 403), medium.com (HTTP 403), sciencedirect.com (HTTP 403), oracle.com (HTTP 403), godaddy.com (HTTP 403), forbes.com (HTTP 403), cisco.com (HTTP 403), sourceforge.net (HTTP 403), researchgate.net (HTTP 403), namecheap.com (HTTP 403), canva.com (HTTP 403), ozon.ru (HTTP 403), reuters.com (HTTP 401), springer.com (HTTP 503), wsj.com (HTTP 401)

</details>

<details><summary>Browser versions tested, for each test</summary>

| Test | <img src="docs/logos/ours.png" width="20" alt=""> Swish | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | <img src="docs/logos/edge.png" width="20" alt=""> Edge | <img src="docs/logos/safari.png" width="20" alt=""> Safari | <img src="docs/logos/opera.png" width="20" alt=""> Opera | Date |
|---|---|---|---|---|---|---|---|
| Speed, memory and footprint (macOS) | 0.1.0 (2f509de) | 159.0.8154.59 | 162.0 | 159.0.4402.55 | 27.2 | 142.0.6098.32 | 2026-12-31 |
| Speed, memory and footprint (Linux) | 0.1.0 (f450ede) | 159.0.8154.112 | 162.0.1 | 159.0.4402.72 | not recorded | 143.0.6115.8 | 2026-12-31 |
| Speed, memory and footprint (Windows) | 0.1.0 (f450ede) | 159.0.8154.59 | 162.0 | 159.0.4402.55 | not recorded | 142.0.6098.63 | 2026-12-31 |
| Popular sites | 0.1.0 (7afcd26) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | 27.2 | 142.0.0.0 | 2026-12-30 |
| Acid1 | 0.1.0 (f450ede) | 159.0.8154.112 | 162.0.1 | 159.0.4402.72 | 27.2 | 142.0.0.0 | 2026-12-31 |
| Acid2 | 0.1.0 (f450ede) | 159.0.8154.112 | 162.0.1 | 159.0.4402.72 | 27.2 | 142.0.0.0 | 2026-12-31 |
| Acid3 | 0.1.0 (f450ede) | 159.0.8154.112 | 162.0.1 | 159.0.4402.72 | 27.2 | 142.0.0.0 | 2026-12-31 |
| HTML5test | 0.1.0 (f450ede) | 159.0.8154.112 | 162.0.1 | 159.0.4402.72 | 27.2 | 142.0.0.0 | 2026-12-31 |
| CSS3 Test | 0.1.0 (f450ede) | 159.0.8154.112 | 162.0.1 | 159.0.4402.72 | 27.2 | 142.0.0.0 | 2026-12-31 |
| Octane 2.0 (Linux) | 0.1.0 (f450ede) | 159.0.8154.112 | 162.0.1 | 159.0.4402.72 | not recorded | not recorded | 2026-12-31 |
| Octane 2.0 (macOS) | 0.1.0 (2f509de) | 159.0.8154.59 | not recorded | not recorded | 27.2 | 142.0.0.0 | 2026-12-31 |
| Speedometer 3.1 (Linux) | 0.1.0 (f450ede) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | not recorded | not recorded | 2026-12-31 |
| Speedometer 3.1 (macOS) | 0.1.0 (2f509de) | 159.0.8154.59 | not recorded | not recorded | 27.2 | 142.0.0.0 | 2026-12-31 |
| Web Platform Tests: WebRTC | 0.1.0 (f450ede) | 159.0.8154.112 | 162.0.1 | 159.0.4402.72 | 27.2 | 142.0.0.0 | 2026-12-31 |
| Web Platform Tests: DOM | 0.1.0 (f450ede) | 159.0.8154.112 | 162.0.1 | 159.0.4402.72 | 27.2 | 142.0.0.0 | 2026-12-31 |
| BrowserAudit | 0.1.0 (f450ede) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | 27.2 | 142.0.0.0 | 2026-12-31 |
| JetStream 3 (Linux) | 0.1.0 (f450ede) | 159.0.8154.112 | 162.0.1 | 159.0.4402.72 | not recorded | not recorded | 2026-12-31 |
| JetStream 3 (macOS) | 0.1.0 (2f509de) | 159.0.8154.59 | not recorded | not recorded | 27.2 | 142.0.0.0 | 2026-12-31 |
| MotionMark 1.3.2 (Linux) | 0.1.0 (f450ede) | 159.0.8154.112 | 162.0.1 | 159.0.4402.72 | not recorded | not recorded | 2026-12-31 |
| MotionMark 1.3.2 (macOS) | 0.1.0 (2f509de) | 159.0.8154.59 | not recorded | not recorded | 27.2 | 142.0.0.0 | 2026-12-31 |
| Kraken 1.1 (Linux) | 0.1.0 (f450ede) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | not recorded | not recorded | 2026-12-31 |
| Kraken 1.1 (macOS) | 0.1.0 (2f509de) | 159.0.8154.59 | not recorded | not recorded | 27.2 | 142.0.0.0 | 2026-12-31 |
| ARES-6 (Linux) | 0.1.0 (f450ede) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | not recorded | not recorded | 2026-12-31 |
| ARES-6 (macOS) | 0.1.0 (2f509de) | 159.0.8154.59 | not recorded | not recorded | 27.2 | 142.0.0.0 | 2026-12-31 |
| badssl.com | 0.1.0 (f450ede) | 159.0.8154.112 | 162.0.1 | 159.0.4402.72 | not recorded | 142.0.0.0 | 2026-12-31 |
| Web Platform Tests: CSS | 0.1.0 (f450ede) | 159.0.8154.112 | 162.0.1 | 159.0.4402.72 | 27.2 | 142.0.0.0 | 2026-12-31 |
| Web Platform Tests: CSP | 0.1.0 (f450ede) | 159.0.8154.112 | 162.0.1 | 159.0.4402.72 | 27.2 | 142.0.0.0 | 2026-12-31 |
| Web Platform Tests: IndexedDB | 0.1.0 (f450ede) | 159.0.8154.112 | 162.0.1 | 159.0.4402.72 | 27.2 | 142.0.0.0 | 2026-12-31 |

</details>

### Feature events

🥇 has the feature, 🥈 has it partly, blank means not at all. There is no bronze in a feature event.

The 33 features that Swish and at least one other browser have in full are not events: they earn no medals and are left out of the table.

| Event | <img src="docs/logos/ours.png" width="20" alt=""> Swish | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | <img src="docs/logos/edge.png" width="20" alt=""> Edge | <img src="docs/logos/safari.png" width="20" alt=""> Safari | <img src="docs/logos/opera.png" width="20" alt=""> Opera | Notes |
|---|:---:|:---:|:---:|:---:|:---:|:---:|---|
| **HTML** | | | | | | | |
| HTML parsing with implied tags and error recovery | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: implied tags, the adoption agency and foster parenting; scripts run when the document has been read, not part way through |
| Forms: typing and submission | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: text editing with selection, clipboard and undo, lists, checkboxes, validation, keyboard focus, GET and POST; no date, colour or file pickers, no contenteditable |
| XML and XHTML documents | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: pages, frames and scripts; entities of the document's own DTD, style sheets, a folding tree, XPath; no XSLT, no Shift_JIS, EUC, Big5 or GBK |
| Frames (iframe, object) | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: frames of the same origin load, run scripts, are drawn and take clicks; those of other origins are pages of their own, each on its own thread with its own script engine, that scroll, take clicks and typing and talk to the page by postMessage. Left: scrolling and typing in frames of the same origin, and most of sandbox |
| **CSS** | | | | | | | |
| Flexbox | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: rows, columns, wrapping, alignment, baselines, gaps, flexible and automatic least sizes, right to left; no vertical writing modes |
| Grid | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: named lines and areas, flexible and repeated tracks, dense packing; subgrid for columns only |
| Web fonts (@font-face) | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: TrueType, OpenType, WOFF and WOFF2, variable weights, unicode-range, colour fonts, font-feature-settings, font-display; no font-palette |
| Transforms, transitions, animations | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: transitions, @keyframes, element.animate() and 2D transforms; 3D ones are flattened |
| CSS Object Model (styleSheets, insertRule, getComputedStyle) | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: rules can be read, inserted and deleted; computed values for the properties the engine supports |
| Multi-column layout | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: columns by count and width, balanced, with gaps, rules, spanning boxes and breaks; the border of a box cut between columns is not carried on |
| Sticky positioning | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: boxes stick to the top of the window; not to other edges or inside scrolling boxes |
| Filters, blend modes and masks | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: every filter function, backdrop-filter, mix-blend-mode, one mask image or gradient; no SVG filters |
| Print and paged media |  | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 |  |
| **Text** | | | | | | | |
| Complex shaping, bidirectional text, font fallback |  | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 |  |
| **Scripting** | | | | | | | |
| JavaScript JIT compiler |  | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish runs JavaScript in an interpreter; Brio has a compiler of one tier, which is off unless BRIO_JIT=on |
| DOM and Web APIs | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: core DOM, events, ranges, timers, fetch, storage, History, observers (mutation, resize, intersection, performance), custom elements; no canvas, workers, IndexedDB or media APIs |
| WebAssembly |  | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 |  |
| Web Workers and Service Workers | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: dedicated workers with ports, nested workers and modules; service workers with the Cache API; no shared workers, and service workers cannot stream their answers |
| **Browser** | | | | | | | |
| Extensions (WebExtensions) | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: content scripts, injected styles, storage and i18n; no background scripts, toolbar buttons or request blocking yet |
| Installs both Chrome (.crx) and Firefox (.xpi) extension packages | 🥈 | 🥈 | 🥈 | 🥈 | 🥈 | 🥈 | Chrome, Edge and Opera take Chrome packages, Firefox takes its own and Safari its own converted form; Swish unpacks both but runs only the parts listed above |
| Bookmarks and history | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: bookmarks and a history kept between runs, with addresses completed from them; no folders, bookmarks bar or import |
| Find in page, text selection, copy | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: find in page, and text selected with the mouse and copied; scripts are not told of the selection, and neither reaches into frames |
| Downloads and printing | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: files that are attachments or cannot be shown are kept in the Downloads folder under a name no file there has, as are links marked download; listed at about:downloads (Ctrl+J). Up to 64 MB, without progress or pausing; no printing |
| Developer tools | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: a docked panel (F12) with a console that evaluates in the page, the DOM tree with matched rules, computed style, box model and element picking, a network log with headers, sources and storage, all read-only; no debugger, no editing of styles or the DOM, no profiler, no request bodies or timings waterfall |
| Accessibility tree and screen-reader support |  | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 |  |
| Process sandboxing and site isolation |  | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 |  |
| Password manager and sync across devices |  | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 |  |
| Installable web apps (PWA) | 🥈 | 🥇 | 🥈 | 🥇 | 🥇 |  | Swish: installs from a manifest, with a window of its own, offline by its service worker, and a shortcut in the system's menu (tried on Windows only); no push, badges or notifications; Firefox: limited on desktop; Opera: not on desktop |
| Menus, context menu and page zoom | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: a menu bar worked by mouse or keyboard, a menu for the place under the other mouse button, zoom that lays the page out anew; no submenus, pages are not told of contextmenu, nothing for images or saving |
| **Graphics and media** | | | | | | | |
| JPEG, GIF, WebP, AVIF images | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: JPEG, WebP and GIF, moving ones too; no AVIF, and no moving WebP or PNG |
| SVG | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: inline and as images, with shapes, gradients, patterns, clipping, masks and text; no filters, markers or text on a path |
| Canvas 2D and WebGL | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: canvas 2D; no WebGL |
| Audio and video playback |  | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 |  |
| GPU-accelerated compositing |  | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | We rasterise on the CPU |
| WebRTC |  | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 |  |
| WebGPU |  | 🥇 | 🥈 | 🥇 | 🥇 | 🥇 | Firefox: shipped on some platforms only |
| Web Audio |  | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 |  |
| Built-in PDF viewer |  | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 |  |
| **Networking** | | | | | | | |
| HTTP/2 and HTTP/3 |  | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 |  |
| Device APIs (WebUSB, Web Serial, Web Bluetooth) |  | 🥇 |  | 🥇 |  | 🥇 | Firefox and Safari do not implement these |
| Proxy and custom certificate settings | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: --proxy or the usual environment variables name an HTTP proxy (the machine itself is reached directly), --ca-file adds certificates to trust; no settings page, no SOCKS or automatic configuration, and WebSockets go direct |
| **Footprint** | | | | | | | |
| Single self-contained executable | 🥇 |  |  |  |  |  |  |
| No telemetry, accounts or background services | 🥇 |  |  |  |  |  | The others collect telemetry by default |
| Engine written in a memory-safe language | 🥇 | 🥈 | 🥈 | 🥈 |  | 🥈 | The others are mostly C++ with some Rust components |
| Starts in under 100 ms | 🥇 |  |  |  |  |  | Measured in the launch benchmarks above |
| Runs as a single process | 🥇 |  |  |  |  |  | The others start several helper processes |
| Builds from source in minutes with one command | 🥇 |  | 🥈 |  |  |  | cargo build; the others need hours and a large toolchain |

The Swish column is kept in step with the code by hand; the other feature columns are curated and may lag their latest releases. The others are complete browsers with JIT-compiling JavaScript engines, GPU compositors and sandboxes, so they do far more work at start-up than this engine does yet: the speed and memory medals will get harder to keep as features land. Generated by `scripts/podium.py`.

<!-- podium:end -->

<!-- engines:start -->

## Brio among the JavaScript engines

**Brio is at place 7 with a score of 4,031**, among the engines of the [JavaScript engines zoo](https://zoo.js.org/), by the zoo's [own tests](https://github.com/ivankra/javascript-zoo). These are the first 10 of 51.

| Place | Engine | Written in | JIT | Score | ES1–ES5 | ES6 | ES2016+ |
|---:|---|---|:---:|---:|---:|---:|---:|
| 1 | [V8](https://v8.dev/) | C++ | ✓ | 47,285 | 100% | 98% | 100% |
| 2 | [JavaScriptCore](https://trac.webkit.org/wiki/JavaScriptCore) | C++ | ✓ | 45,366 | 100% | 100% | 100% |
| 3 | [ChakraCore / Chakra Edge](https://github.com/chakra-core/ChakraCore.git) ¹ | C++ | ✓ | 30,263 | 100% | 96% | 50% |
| 4 | [SpiderMonkey](https://spidermonkey.dev/) | C++ | ✓ | 19,782 | 100% | 98% | 100% |
| 5 | [GraalJS](https://www.graalvm.org/javascript/) | Java | ✓ | 11,531 | 100% | 98% | 100% |
| 6 | JScript9 / Chakra | C++ | ✓ | 4,324 | 99% | 11% | 2% |
| **7** | <img src="docs/logos/brio.png" width="18" alt=""> **Brio** | **Rust** |  | **4,031** | **100%** | **98%** | **100%** |
| 8 | [Nashorn](https://openjdk.org/projects/nashorn/) | Java | ✓ | 3,761 | 99% | 30% | 3% |
| 9 | [iv / lv5](https://github.com/Constellation/iv.git) | C++ | ✓ | 3,251 | 98% | 16% | 1% |
| 10 | [Hermes V1](https://hermesengine.dev/) | C++ |  | 2,432 | 98% | 90% | 81% |

The score is that of the V8 benchmark suite, version 7; higher is better, and the fastest engine has 47,285. Those of the others are the zoo's, from its own machine. Brio's is measured by CI and put on the same scale with QuickJS-NG, which runs next to it: Brio got 2,954 there and QuickJS-NG 688, which has 939 in the zoo. Engines with a tick under JIT compile scripts to machine code; the others interpret them. The last columns are the shares of the zoo's conformance tests passed.

¹ Does not get through all eight benchmarks; the score is the mean of those it can do.

<!-- engines:end -->

## Where it stands

This is an early engine. The numbers below are measured anew by CI on every push.

<!-- stands:start -->
### Conformance

<a id="rank-acid1"></a>

**Acid1**

| Place | Browser | Pixels as in Chrome's picture | Passes |
|---:|---|---:|---:|
| 1 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 100.00% | yes |
| 1 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 100.00% | yes |
| 1 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 100.00% | yes |
| **4** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **99.08%** | **yes** |
| 5 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 97.76% | yes |
| 6 | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 17.32% | no |

<a id="rank-acid2"></a>

**Acid2**

| Place | Browser | Pixels as in Chrome's picture | Passes |
|---:|---|---:|---:|
| 1 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 100.00% | yes |
| 1 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 100.00% | yes |
| 1 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 100.00% | yes |
| **4** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **99.96%** | **yes** |
| 5 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 99.76% | yes |
| 6 | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 98.28% | yes |

Each browser's picture of the page is laid over Chrome's, which is why Chrome has all of its pixels. 95% and over passes: between engines, font anti-aliasing accounts for the last few.

<a id="rank-acid3"></a>

**Acid3**

| Place | Browser | Score (of 100) |
|---:|---|---:|
| **1** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **99** |
| 2 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 96 |
| 2 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 96 |
| 2 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 96 |
| 2 | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 96 |
| 2 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 96 |

<a id="rank-html5test"></a>

**HTML5test**

| Place | Browser | Score (of 555) |
|---:|---|---:|
| 1 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 521 |
| 1 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 521 |
| 1 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 521 |
| 4 | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 515 |
| 5 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 513 |
| **6** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **342** |

<a id="rank-css3test"></a>

**CSS3 Test**

| Place | Browser | CSS features recognised |
|---:|---|---:|
| 1 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 73% |
| 1 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 73% |
| 1 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 73% |
| 4 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 68% |
| 4 | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 68% |
| **6** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **39%** |

<a id="rank-wpt-dom"></a>

**Web Platform Tests: DOM**

| Place | Browser | Subtests passed |
|---:|---|---:|
| 1 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 13763 |
| 1 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 13763 |
| 1 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 13763 |
| 1 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 13763 |
| 5 | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 13616 |
| **6** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **12039** |

<a id="rank-wpt-css"></a>

**Web Platform Tests: CSS**

| Place | Browser | Subtests passed |
|---:|---|---:|
| 1 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 420 |
| 1 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 420 |
| 1 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 420 |
| **4** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **414** |
| 4 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 414 |
| 6 | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 413 |

<a id="rank-wpt-csp"></a>

**Web Platform Tests: CSP**

| Place | Browser | Subtests passed |
|---:|---|---:|
| **1** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **15** |
| 1 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 15 |
| 1 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 15 |
| 1 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 15 |
| 1 | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 15 |
| 1 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 15 |

<a id="rank-wpt-idb"></a>

**Web Platform Tests: IndexedDB**

| Place | Browser | Subtests passed |
|---:|---|---:|
| 1 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 173 |
| 1 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 173 |
| 1 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 173 |
| 1 | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 173 |
| 1 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 173 |
| **6** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **172** |

<a id="rank-wpt-webrtc"></a>

**Web Platform Tests: WebRTC**

| Place | Browser | Subtests passed |
|---:|---|---:|
| 1 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 265 |
| 2 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 220 |
| 2 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 220 |
| 4 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 204 |
| 5 | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 192 |
| **–** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **no result** |

<a id="rank-browseraudit"></a>

**BrowserAudit**

| Place | Browser | Security tests passed |
|---:|---|---:|
| 1 | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 402 |
| 2 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 400 |
| 3 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 399 |
| 4 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 398 |
| 5 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 397 |
| **6** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **349** |

<a id="rank-badssl"></a>

**badssl.com**

| Place | Browser | Servers treated as they should be |
|---:|---|---:|
| 1 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 37 |
| 1 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 37 |
| 1 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 37 |
| 4 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 29 |
| **–** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **no result** |
| – | <img src="docs/logos/safari.png" width="20" alt=""> Safari | no result |

### Benchmark suites

These depend on how fast the machine is, so there is a table for each: Linux, and a Mac, which is the only place Safari runs. Each ranks the browsers that were run on that machine; a figure in one is not to be held against a figure in the other.

<a id="rank-octane"></a>

**Octane 2.0 on Linux**

| Place | Browser | Score |
|---:|---|---:|
| 1 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 50802 |
| 2 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 46083 |
| 3 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 34611 |
| **4** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **4124** |

**Octane 2.0 on a Mac**

| Place | Browser | Score |
|---:|---|---:|
| 1 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 74221 |
| 2 | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 62302 |
| 3 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 34458 |
| **4** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **4232** |

<a id="rank-speedometer"></a>

**Speedometer 3.1 on Linux**

| Place | Browser | Runs per minute |
|---:|---|---:|
| 1 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 26.2 |
| 2 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 20.5 |
| 3 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 17.7 |
| **4** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **2.6** |

**Speedometer 3.1 on a Mac**

| Place | Browser | Runs per minute |
|---:|---|---:|
| 1 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 23.0 |
| 2 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 20.3 |
| 3 | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 15.4 |
| **4** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **2.6** |

<a id="rank-jetstream"></a>

**JetStream 3 on Linux**

| Place | Browser | Score |
|---:|---|---:|
| 1 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 153.3 |
| 2 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 141.7 |
| 3 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 103.5 |
| **–** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **no result** |

**JetStream 3 on a Mac**

| Place | Browser | Score |
|---:|---|---:|
| 1 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 245.0 |
| 2 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 178.3 |
| 3 | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 159.9 |
| **–** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **no result** |

<a id="rank-motionmark"></a>

**MotionMark 1.3.2 on Linux**

| Place | Browser | Score |
|---:|---|---:|
| 1 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 1197.0 |
| 2 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 1038.8 |
| 3 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 731.7 |
| **–** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **no result** |

**MotionMark 1.3.2 on a Mac**

| Place | Browser | Score |
|---:|---|---:|
| 1 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 513.9 |
| 2 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 436.1 |
| **–** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **no result** |
| – | <img src="docs/logos/safari.png" width="20" alt=""> Safari | no result |

<a id="rank-kraken"></a>

**Kraken 1.1 on Linux**

| Place | Browser | Time |
|---:|---|---:|
| 1 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 438 ms |
| 2 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 444 ms |
| 3 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 574 ms |
| **–** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **no result** |

**Kraken 1.1 on a Mac**

| Place | Browser | Time |
|---:|---|---:|
| 1 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 474 ms |
| 2 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 498 ms |
| 3 | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 543 ms |
| **–** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **no result** |

<a id="rank-ares6"></a>

**ARES-6 on Linux**

| Place | Browser | Time |
|---:|---|---:|
| 1 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 9.3 ms |
| 2 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 10.0 ms |
| 3 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 15.4 ms |
| **4** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **79.2 ms** |

**ARES-6 on a Mac**

| Place | Browser | Time |
|---:|---|---:|
| 1 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 10.4 ms |
| 2 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 10.9 ms |
| 3 | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 13.6 ms |
| **4** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **80.2 ms** |

### Speed, memory and size

**Speed**

| Place | Browser | Median | Fastest | Slowest |
|---:|---|---:|---:|---:|
| **1** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **55 ms** | **9 ms** | **166 ms** |
| 2 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 1418 ms | 443 ms | 2321 ms |
| 3 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 1719 ms | 860 ms | 2666 ms |
| 4 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 2086 ms | 681 ms | 2831 ms |
| – | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 9986 ms† | 9662 ms | 10569 ms |
| – | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 1392 ms† | 541 ms | 2824 ms |

The time from launching the browser to the pixels of a page, over the 14 benchmark pages on each system (Linux, Windows, macOS): the median of them, and the fastest and the slowest. Each page has its own row in the measured events above.

**Start-up**

| Place | Browser | Mean | Fastest | Slowest |
|---:|---|---:|---:|---:|
| **1** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **166 ms** | **35 ms** | **711 ms** |
| 2 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 478 ms | 252 ms | 1099 ms |
| 3 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 562 ms | 319 ms | 1261 ms |
| 4 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 565 ms | 362 ms | 950 ms |
| 5 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 1377 ms | 1119 ms | 1874 ms |
| 6 | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 2719 ms | 2534 ms | 4406 ms |

The time from launching the browser as its user does, with a new profile, to its window being on the screen, over the systems (Linux, Windows, macOS). No page is asked for and no picture is taken, so every browser is measured the same way.

**Memory**

| Place | Browser | Median | Least | Most |
|---:|---|---:|---:|---:|
| **1** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **28 MB** | **9 MB** | **109 MB** |
| 2 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 200 MB | 140 MB | 282 MB |
| 3 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 227 MB | 184 MB | 271 MB |
| 4 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 294 MB | 184 MB | 420 MB |
| – | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 239 MB† | 214 MB | 333 MB |
| – | <img src="docs/logos/safari.png" width="20" alt=""> Safari | not measured |  |  |

The most memory unique to the process tree while showing each of the same pages.

<a id="rank-size"></a>

**Install size**

| Place | Browser | Mean | Smallest | Largest |
|---:|---|---:|---:|---:|
| **1** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **12.2 MB** | **9 MB** | **15 MB** |
| 2 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 401.7 MB | 314 MB | 530 MB |
| 3 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 479.0 MB | 393 MB | 590 MB |
| 4 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 579.4 MB | 458 MB | 754 MB |
| 5 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 938.0 MB | 687 MB | 1171 MB |
| – | <img src="docs/logos/safari.png" width="20" alt=""> Safari | not measured |  |  |

Over the systems (Linux, Windows, macOS). Safari's engine is part of macOS, so its size cannot be told apart.

<details><summary>Footprint of one page, and the most popular sites (6 tables)</summary>

**Processes started to show one page**

| Place | Browser | Processes |
|---:|---|---:|
| **1** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **1** |
| 2 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 6 |
| 3 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 12 |
| 4 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 15 |
| – | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 4† |
| – | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 10† |

**CPU time to show the 55,000-node document**

| Place | Browser | CPU time |
|---:|---|---:|
| **1** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **109 ms** |
| 2 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 1898 ms |
| 3 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 2454 ms |
| 4 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 2760 ms |
| – | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 73957 ms† |
| – | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 2466 ms† |

**Disk written by a first run (new profile)**

| Place | Browser | Written |
|---:|---|---:|
| **1** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **0.0 MB** |
| 2 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 2.9 MB |
| 3 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 5.6 MB |
| 4 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 15.6 MB |
| – | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 0.0 MB† |
| – | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 7.4 MB† |

**Sites loaded without an error (of the 100 most popular)**

| Place | Browser | Sites |
|---:|---|---:|
| 1 | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 100 |
| 2 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 86 |
| **3** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **79** |
| 4 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 71 |
| 5 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 70 |
| 5 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 70 |

**Most sites in a row without an error**

| Place | Browser | Sites in a row |
|---:|---|---:|
| 1 | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 100 |
| 2 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 30 |
| **3** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **22** |
| 4 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 13 |
| 4 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 13 |
| 4 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 13 |

**Median time to load a site (64 that all of them loaded)**

| Place | Browser | Median time |
|---:|---|---:|
| 1 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 1.3 s |
| 2 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 1.4 s |
| 3 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 1.4 s |
| **4** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **2.9 s** |
| – | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 0.0 s† |
| – | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 1.4 s† |

† Measured apart from the rest, so shown but not ranked: run on a Mac, which is another machine, or, for speed and memory, steered through WebDriver, whose own start is in the time.

</details>
<!-- stands:end -->

The speed and size results come with an obvious caveat: Chrome, Firefox and Edge are complete browsers
with JIT-compiling JavaScript engines, GPU compositors and sandboxes. This engine does much less, so it has much less to
start up. The benchmark pages only use features all four browsers support, so the output is comparable,
but the gap will narrow as features land. The CI run on every push keeps the comparison honest.

## Results

Every push runs three jobs in GitHub Actions (see the run summary for the tables):

* **Benchmark** on Linux, Windows and macOS: launch-to-pixels time and peak memory for Swish,
  Chrome, Firefox and Edge across fourteen generated pages (layout, style matching, painting, images,
  forms and three JavaScript workloads), plus install size, process count, CPU time and first-run disk use.
* **Conformance**: Acid1, Acid2, Acid3, HTML5test, CSS3 Test, Octane 2.0, Speedometer 3.1 and fixed
  subsets of the Web Platform Tests (DOM, WebRTC), with scores read back from each browser.
* **Build and test** on all three platforms. What needs a Mac (Safari, too) is a workflow of its own, as GitHub often has none to give.
* **Test coverage**: the unit tests must cover at least the share of the code in `results/coverage.json`. When they cover
  more, that becomes the new floor, so it only goes up.

A final job regenerates the podium above from those results and commits it.

## Build and run

```sh
cargo build --release

# Open a window
./target/release/swish https://example.com

# Render to a PNG without a window
./target/release/swish --screenshot=out.png --window-size=1024,768 https://example.com

# Per-phase timings (parse, style, layout, paint) as JSON on stderr
./target/release/swish --screenshot=out.png --timing page.html

# What the developer tools know, without a window
./target/release/swish --dump-dom page.html                # the document as a tree
./target/release/swish --dump-network https://example.com  # the requests the page made
./target/release/swish --inspect='h1' page.html            # an element's box, rules and computed style
./target/release/swish --headless --console page.html      # console output and script errors
```

![A new tab in Swish](docs/window.png)

![Swish's help page](docs/help.png)

### Extensions

Chrome packages (`.crx`, `.zip` or an unpacked folder) and Firefox packages (`.xpi`) both load:

```sh
./target/release/swish --install-extension=examples/extensions/reading-mode   # keep it in the profile
./target/release/swish --load-extension=some-addon.xpi https://example.com    # this run only
./target/release/swish --list-extensions
./target/release/swish --remove-extension=ID
```

`about:extensions` lists what is loaded. So far an extension's content scripts and styles run on the
pages its match patterns cover, with `chrome.*` / `browser.*` `storage`, `i18n` and `runtime.getURL`;
background scripts, toolbar buttons and request blocking are still to come (see [ROADMAP.md](ROADMAP.md)).

The window has a menu bar (File, Edit, View, History, Bookmarks, Help): press a title, or `Alt` or `F10` and then the arrow
keys, `Enter` and `Esc`; `Alt` with a letter (`F`, `E`, `V`, `S`, `B`, `H`) opens one menu. Each entry names its key, and what cannot be done just now is grey. The other mouse button opens a
menu for the place on the page (back, forward, reload, the link there, copy, and cut and paste in a field) or for the address field.

In the window: `Ctrl+L` focuses the address bar, `Ctrl+T` / `Ctrl+W` open and close tabs, `Ctrl+N` opens a new window and `Ctrl+Shift+N` a private one, `Ctrl+Tab`
switches between them, `Alt+Left` / `Alt+Right` go back and forward, `F5`
reloads, `Ctrl+D` bookmarks the page, `Ctrl+Shift+O` and `Ctrl+H` show bookmarks and history, `F9` shows only the article of a page, `Ctrl+O` opens a file, `Ctrl++` / `Ctrl+-` / `Ctrl+0` (or `Ctrl` and the wheel) make the page larger, smaller or its own size (the address field says how much while it is not 100%), `Ctrl+X` / `Ctrl+C` / `Ctrl+V` / `Ctrl+A` cut, copy, paste and select all in a field of the page, the address field or the find bar, `Ctrl+F` finds text in the page (`Enter` and `Shift+Enter` go from place to place), and the mouse wheel, arrow keys, `PageUp` / `PageDown`, `Home` and `End` scroll.

`F12` (or `Ctrl+Shift+I`) opens the developer tools under the page. The **Console** shows what the page
logs and what goes wrong in its scripts, with the file and line, and works out what is typed on its
last line in the page (`Up` and `Down` bring back what was asked before). **Elements** shows the
document as a tree that opens and closes; the element chosen there is marked on the page, margin,
border, padding and content, and beside the tree are the rules that speak of it (those overridden
struck through), its computed style and its box. `Ctrl+Shift+C`, or the ring at the end of the bar,
picks an element by pointing at it in the page. **Network** lists the requests made from when the
tools were first opened (`F5` to see a page's from the start), each with its method, status, type,
size and time, and its request and response headers when chosen. **Sources** shows the text of the
page's scripts and stylesheets, and **Storage** its cookies and local storage. The tools only show:
they do not yet change styles or the document, and there is no debugger. `--devtools[=PANE]` opens
the window with them showing.

## Run the comparisons yourself

```sh
pip install psutil pillow selenium
python bench/gen_pages.py        # generate the page corpus
python bench/run.py              # time, memory and install size against installed browsers
python conformance/run.py        # Acid1-3, HTML5test, CSS3 Test, Octane, Speedometer, WPT subsets
python scripts/podium.py         # rebuild the podium from results/*.json
python scripts/badges.py         # rebuild the badges, lines of code included
```

The engine and Brio also have benchmarks of their own, which [CodSpeed](https://app.codspeed.io/marksmayo/browser)
runs on every pull request and compares with `main`: `benches/render.rs` parses, loads (style, scripts and
layout) and paints each page of the corpus, and `brio/benches/engine.rs` starts Brio, parses the scripts of
the browser and runs small programs in `brio/benches/js`.

```sh
python bench/gen_pages.py        # the pages the engine benchmarks read
cargo bench --workspace          # time them here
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
| `src/js.rs` | The bridge between scripts and pages: the native DOM primitives that `dom.js` calls |
| `brio/` | Brio, the JavaScript engine: parser, bytecode compiler, interpreter with inline caches, garbage collector, regular expressions, built-in objects; usable on its own (`cargo run -p brio -- file.js`) |
| `src/dom.js` | The DOM API itself (nodes, events, traversal, ranges, timers, style sheets, SVG interfaces), written in JavaScript on those primitives |
| `src/ext.rs` | Extensions: `.crx` / `.xpi` unpacking, manifests, match patterns, the installed set |
| `src/shell.rs` | Window: tabs, toolbar, address bar, scrolling and navigation |
| `src/devtools.rs`, `src/shell/dev.rs` | Developer tools: what a page's thread tells of its console, document, styles, requests and storage, and the panel that shows it |

Layout, style, painting and JavaScript are all written from scratch. The JavaScript engine starts only
when a page actually has a script, so script-free pages pay nothing for it.

Why it is fast: one process, no intermediate display list, layout in a single top-down pass, fonts
loaded lazily from known paths instead of scanning the system, a glyph cache, and rule matching indexed
by id, class and tag.

## Roadmap

See [ROADMAP.md](ROADMAP.md) for everything still to do, including support for Chrome and Firefox
extensions. Next up: scripts that keep running after load, HTML5test features (canvas, storage, forms),
image formats and web fonts, flexbox and grid.

## Licence

MIT. See [LICENSE](LICENSE).
