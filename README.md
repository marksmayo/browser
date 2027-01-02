# <img src="docs/logos/ours.png" width="40" alt=""> Swish

<!-- badges:start -->
[![CI](https://github.com/marksmayo/browser/actions/workflows/ci.yml/badge.svg)](https://github.com/marksmayo/browser/actions/workflows/ci.yml)
[![CodSpeed](https://img.shields.io/endpoint?url=https://codspeed.io/badge.json)](https://app.codspeed.io/marksmayo/browser?utm_source=badge)
[![license: MIT](https://img.shields.io/badge/license-MIT-blue)](LICENSE)
[![platforms: Windows | macOS | Linux](https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux-555)](https://github.com/marksmayo/browser/actions/workflows/ci.yml)
[![Last commit](https://img.shields.io/github/last-commit/marksmayo/browser)](https://github.com/marksmayo/browser/commits/main)
[![coverage: 92%](https://img.shields.io/badge/coverage-92%25-brightgreen)](#results)
[![install size: 21.5 MB](https://img.shields.io/badge/install%20size-21.5%20MB-informational)](#rank-size)

**Gliss**, the rendering engine<br>
[![Gliss: from scratch](https://img.shields.io/badge/Gliss-from%20scratch-6a4be0)](ROADMAP.md)
[![Acid1: pass](https://img.shields.io/badge/Acid1-pass-brightgreen)](#rank-acid1)
[![Acid2: pass](https://img.shields.io/badge/Acid2-pass-brightgreen)](#rank-acid2)
[![Acid3: #1, 99/100](https://img.shields.io/badge/Acid3-%231%2C%2099%2F100-yellowgreen)](#rank-acid3)
[![HTML5test: #6, 432/555](https://img.shields.io/badge/HTML5test-%236%2C%20432%2F555-yellowgreen)](#rank-html5test)
[![CSS3 Test: #6, 47% (best: 73%)](https://img.shields.io/badge/CSS3%20Test-%236%2C%2047%25%20%28best%3A%2073%25%29-yellow)](#rank-css3test)
[![WPT DOM: #6, 12,046 (best: 13,763)](https://img.shields.io/badge/WPT%20DOM-%236%2C%2012%2C046%20%28best%3A%2013%2C763%29-yellowgreen)](#rank-wpt-dom)
[![WPT CSS: #4, 418 (best: 420)](https://img.shields.io/badge/WPT%20CSS-%234%2C%20418%20%28best%3A%20420%29-yellowgreen)](#rank-wpt-css)
[![WPT WebRTC: #2, 263 (best: 265)](https://img.shields.io/badge/WPT%20WebRTC-%232%2C%20263%20%28best%3A%20265%29-yellowgreen)](#rank-wpt-webrtc)
[![WPT CSP: #1, 15 (best: 15)](https://img.shields.io/badge/WPT%20CSP-%231%2C%2015%20%28best%3A%2015%29-brightgreen)](#rank-wpt-csp)
[![WPT IndexedDB: #6, 172 (best: 173)](https://img.shields.io/badge/WPT%20IndexedDB-%236%2C%20172%20%28best%3A%20173%29-yellowgreen)](#rank-wpt-idb)
[![BrowserAudit: #6, 364 (best: 402)](https://img.shields.io/badge/BrowserAudit-%236%2C%20364%20%28best%3A%20402%29-yellowgreen)](#rank-browseraudit)
[![badssl.com: does not finish yet](https://img.shields.io/badge/badssl.com-does%20not%20finish%20yet-lightgrey)](#rank-badssl)
[![Speedometer 3.1: #5, 1.52 (best: 22.9)](https://img.shields.io/badge/Speedometer%203.1-%235%2C%201.52%20%28best%3A%2022.9%29-orange)](#rank-speedometer)
[![MotionMark 1.3.2: does not finish yet](https://img.shields.io/badge/MotionMark%201.3.2-does%20not%20finish%20yet-lightgrey)](#rank-motionmark)

**Brio**, the JavaScript engine<br>
[![Brio: from scratch](https://img.shields.io/badge/Brio-from%20scratch-f2664f)](#brio-among-the-javascript-engines)
[![JetStream 3: does not finish yet](https://img.shields.io/badge/JetStream%203-does%20not%20finish%20yet-lightgrey)](#rank-jetstream)
[![Octane 2.0: #5, 6,372 (best: 71,596)](https://img.shields.io/badge/Octane%202.0-%235%2C%206%2C372%20%28best%3A%2071%2C596%29-orange)](#rank-octane)
[![Kraken 1.1: does not finish yet](https://img.shields.io/badge/Kraken%201.1-does%20not%20finish%20yet-lightgrey)](#rank-kraken)
[![ARES-6: #5, 92.39 ms (best: 11.92 ms)](https://img.shields.io/badge/ARES--6-%235%2C%2092.39%20ms%20%28best%3A%2011.92%20ms%29-orange)](#rank-ares6)
[![ECMA-262: #5, 96.55% (best: 99.67%)](https://img.shields.io/badge/ECMA--262-%235%2C%2096.55%25%20%28best%3A%2099.67%25%29-yellowgreen)](#rank-es262)
[![ES.Next: #5, 30.47% (best: 56.59%)](https://img.shields.io/badge/ES.Next-%235%2C%2030.47%25%20%28best%3A%2056.59%25%29-yellow)](#rank-esnext)
[![JS engines zoo: #7, 3,768 (best: 47,285)](https://img.shields.io/badge/JS%20engines%20zoo-%237%2C%203%2C768%20%28best%3A%2047%2C285%29-orange)](#brio-among-the-javascript-engines)
[![ES1 to ES5: 100%](https://img.shields.io/badge/ES1%20to%20ES5-100%25-brightgreen)](#brio-among-the-javascript-engines)
[![ES6: 98.1%](https://img.shields.io/badge/ES6-98.1%25-yellowgreen)](#brio-among-the-javascript-engines)
[![ES2016+: 100%](https://img.shields.io/badge/ES2016%2B-100%25-brightgreen)](#brio-among-the-javascript-engines)

[![lines of code: 193,144](https://img.shields.io/badge/lines%20of%20code-193%2C144-informational)](https://github.com/marksmayo/browser)
[![Rust: 173,338](https://img.shields.io/badge/Rust-173%2C338-dea584?logo=rust&logoColor=white)](https://github.com/marksmayo/browser/search?l=Rust)
[![JavaScript: 16,372](https://img.shields.io/badge/JavaScript-16%2C372-f1e05a?logo=javascript&logoColor=white)](https://github.com/marksmayo/browser/search?l=JavaScript)
[![Python: 3,069](https://img.shields.io/badge/Python-3%2C069-3572a5?logo=python&logoColor=white)](https://github.com/marksmayo/browser/search?l=Python)
[![YAML: 362](https://img.shields.io/badge/YAML-362-cb171e?logo=yaml&logoColor=white)](https://github.com/marksmayo/browser/search?l=YAML)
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

<p align="center"><img alt="1. Safari, 41 gold of 52; 2. Opera, 42 gold of 75; 3. Chrome, 47 gold of 91; 4. Edge, 43 gold of 91; 5. Firefox, 40 gold of 91; 6. Swish, 35 gold of 91" src="docs/podium.svg" width="860"></p>

| Place | Browser | Score | 🥇 Gold | 🥈 Silver | 🥉 Bronze | No medal | Events |
|---:|---|---:|---:|---:|---:|---:|---:|
| 1 | <img src="docs/logos/safari.png" width="20" alt=""> Safari | **79%** | 41 | 2 | 0 | 9 | 52 |
| 2 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | **56%** | 42 | 11 | 5 | 17 | 75 |
| 3 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | **52%** | 47 | 33 | 7 | 4 | 91 |
| 4 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | **47%** | 43 | 3 | 11 | 34 | 91 |
| 5 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | **44%** | 40 | 11 | 25 | 15 | 91 |
| 6 | <img src="docs/logos/ours.png" width="20" alt=""> Swish | **38%** | 35 | 28 | 1 | 27 | 91 |

The score is the share of golds in the events a browser could win, and places them; then silvers count, then bronzes. An event is open to a browser if it was ranked there, or was run and came to nothing. It is not if the browser could not be run or measured for it: Safari only exists on a Mac, and is not measured for speed and memory beside the rest, nor is Opera for speed. Where the medals come from (🥇 / 🥈 / 🥉):

| Events | <img src="docs/logos/safari.png" width="20" alt=""> Safari | <img src="docs/logos/opera.png" width="20" alt=""> Opera | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | <img src="docs/logos/edge.png" width="20" alt=""> Edge | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | <img src="docs/logos/ours.png" width="20" alt=""> Swish |
|---|:---:|:---:|:---:|:---:|:---:|:---:|
| Speed | 0 / 0 / 0 | 0 / 1 / 0 | 0 / 12 / 3 | 0 / 0 / 2 | 0 / 2 / 10 | 15 / 0 / 0 |
| Memory | 0 / 0 / 0 | 0 / 0 / 0 | 0 / 13 / 1 | 0 / 0 / 0 | 0 / 1 / 13 | 14 / 0 / 0 |
| Footprint | 0 / 0 / 0 | 0 / 0 / 2 | 0 / 2 / 0 | 0 / 0 / 1 | 0 / 2 / 1 | 4 / 0 / 0 |
| Popular sites | 2 / 0 / 0 | 0 / 1 / 0 | 0 / 0 / 1 | 0 / 0 / 0 | 1 / 2 / 0 | 0 / 1 / 1 |
| Conformance | 4 / 1 / 0 | 7 / 8 / 3 | 11 / 5 / 2 | 7 / 2 / 8 | 6 / 1 / 1 | 2 / 1 / 0 |
| Features | 35 / 1 / 0 | 35 / 1 / 0 | 36 / 1 / 0 | 36 / 1 / 0 | 33 / 3 / 0 | 0 / 26 / 0 |
| **All events** | **41 / 2 / 0** | **42 / 11 / 5** | **47 / 33 / 7** | **43 / 3 / 11** | **40 / 11 / 25** | **35 / 28 / 1** |

### Measured events

Ranked on results from the CI run (Linux, Windows, macOS; averaged where an event ran on more than one system). Lower is better for time, memory and size; higher is better for scores. In the conformance tests every browser with a score is ranked: a medal for the first three places, the place itself after that, and browsers with the same score share one. Popular sites and conformance run on Linux, but Safari only exists on a Mac, and is run there, as Opera is where it cannot be had on Linux: † marks a result that depends on the speed of that other machine, which is shown but earns no medal. Safari and Opera cannot be told to load a page and write a picture of it from the command line, which is how speed and memory are measured: they are steered, and the time that takes keeps their speed out of the ranking, though not Opera's memory; Safari's engine is part of macOS, so its size cannot be told apart.

| Event | <img src="docs/logos/ours.png" width="20" alt=""> Swish | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | <img src="docs/logos/edge.png" width="20" alt=""> Edge | <img src="docs/logos/safari.png" width="20" alt=""> Safari | <img src="docs/logos/opera.png" width="20" alt=""> Opera |
|---|---:|---:|---:|---:|---:|---:|
| **Speed** | | | | | | |
| Start-up: launch to a window on the screen | 🥇 136 ms | 🥉 609 ms | 1573 ms | 729 ms | 2988 ms | 🥈 561 ms |
| Launch to pixels: blank page | 🥇 18 ms | 🥈 1049 ms | 🥉 1590 ms | 1849 ms | 10216 ms† | 1387 ms† |
| Launch to pixels: long article | 🥇 38 ms | 🥈 1188 ms | 2188 ms | 🥉 1794 ms | 10229 ms† | 1436 ms† |
| Launch to pixels: 1,500-row table | 🥇 75 ms | 🥈 1550 ms | 🥉 1737 ms | 1798 ms | 10574 ms† | 1615 ms† |
| Launch to pixels: 600 floats | 🥇 23 ms | 🥈 1209 ms | 🥉 1618 ms | 1690 ms | 9697 ms† | 1094 ms† |
| Launch to pixels: deeply nested boxes | 🥇 23 ms | 🥈 985 ms | 🥉 1100 ms | 1579 ms | 9627 ms† | 1097 ms† |
| Launch to pixels: 55,000-node document | 🥇 124 ms | 🥈 1228 ms | 🥉 1299 ms | 1785 ms | 10341 ms† | 1283 ms† |
| Launch to pixels: 3,000 rows built by JavaScript | 🥇 152 ms | 🥈 1240 ms | 🥉 1668 ms | 1920 ms | 10292 ms† | 1483 ms† |
| Launch to pixels: 1,500 style rules on 4,000 elements | 🥇 124 ms | 🥉 1296 ms | 🥈 1188 ms | 1804 ms | 9983 ms† | 1418 ms† |
| Launch to pixels: 1,500 overlapping positioned boxes | 🥇 30 ms | 🥈 1102 ms | 🥉 1284 ms | 1587 ms | 10410 ms† | 1385 ms† |
| Launch to pixels: 18,000 inline spans and links | 🥇 98 ms | 🥉 1206 ms | 🥈 1128 ms | 1701 ms | 9711 ms† | 1334 ms† |
| Launch to pixels: 200 PNG images | 🥇 38 ms | 🥈 1208 ms | 🥉 1754 ms | 2050 ms | 10542 ms† | 1317 ms† |
| Launch to pixels: 1,200 form controls | 🥇 29 ms | 🥈 1390 ms | 🥉 1744 ms | 1785 ms | 10188 ms† | 1286 ms† |
| Launch to pixels: JavaScript computation (sieve, sort, strings, JSON) | 🥇 114 ms | 🥈 1158 ms | 1753 ms | 🥉 1623 ms | 10097 ms† | 1403 ms† |
| Launch to pixels: DOM queries and updates from JavaScript | 🥇 147 ms | 🥈 1044 ms | 🥉 1435 ms | 1722 ms | 10475 ms† | 1214 ms† |
| **Memory** | | | | | | |
| Peak memory: blank page | 🥇 12 MB | 🥈 168 MB | 🥉 211 MB | 238 MB | not measured | 225 MB |
| Peak memory: long article | 🥇 28 MB | 🥈 186 MB | 🥉 218 MB | 257 MB | not measured | 233 MB |
| Peak memory: 1,500-row table | 🥇 54 MB | 🥉 291 MB | 🥈 227 MB | 372 MB | not measured | 298 MB |
| Peak memory: 600 floats | 🥇 22 MB | 🥈 175 MB | 🥉 212 MB | 257 MB | not measured | 227 MB |
| Peak memory: deeply nested boxes | 🥇 22 MB | 🥈 178 MB | 🥉 208 MB | 257 MB | not measured | 228 MB |
| Peak memory: 55,000-node document | 🥇 108 MB | 🥈 246 MB | 🥉 266 MB | 325 MB | not measured | 275 MB |
| Peak memory: 3,000 rows built by JavaScript | 🥇 75 MB | 🥈 215 MB | 🥉 232 MB | 291 MB | not measured | 257 MB |
| Peak memory: 1,500 style rules on 4,000 elements | 🥇 58 MB | 🥈 216 MB | 🥉 233 MB | 296 MB | not measured | 252 MB |
| Peak memory: 1,500 overlapping positioned boxes | 🥇 20 MB | 🥈 188 MB | 🥉 209 MB | 260 MB | not measured | 234 MB |
| Peak memory: 18,000 inline spans and links | 🥇 85 MB | 🥈 233 MB | 🥉 239 MB | 301 MB | not measured | 268 MB |
| Peak memory: 200 PNG images | 🥇 18 MB | 🥈 177 MB | 🥉 205 MB | 251 MB | not measured | 230 MB |
| Peak memory: 1,200 form controls | 🥇 25 MB | 🥈 187 MB | 🥉 226 MB | 265 MB | not measured | 247 MB |
| Peak memory: JavaScript computation (sieve, sort, strings, JSON) | 🥇 39 MB | 🥈 173 MB | 🥉 211 MB | 248 MB | not measured | 232 MB |
| Peak memory: DOM queries and updates from JavaScript | 🥇 49 MB | 🥈 190 MB | 🥉 226 MB | 270 MB | not measured | 238 MB |
| **Footprint** | | | | | | |
| Install size | 🥇 21.5 MB | 579.4 MB | 🥈 401.7 MB | 938.0 MB | not measured | 🥉 479.0 MB |
| Processes started to show one page | 🥇 1 | 12 | 🥈 6 | 15 | 4† | 🥉 10 |
| CPU time to show the 55,000-node document | 🥇 117 ms | 🥈 1656 ms | 🥉 1807 ms | 2373 ms | 68923 ms† | 2287 ms† |
| Disk written by a first run (new profile) | 🥇 0.0 MB | 🥈 2.9 MB | 14.8 MB | 🥉 5.6 MB | 0.0 MB† | 7.4 MB† |
| **Popular sites** | | | | | | |
| Sites loaded without an error (of the 100 most popular) | 🥉 79 | 69 | 🥈 84 | 71 | 🥇 100 | 72 |
| Most sites in a row without an error | 🥈 22 | 13 | 🥈 22 | 13 | 🥇 100 | 16 |
| Median time to load a site (67 that all of them loaded) | 2.0 s | 🥉 1.7 s | 🥇 1.5 s | 1.8 s | 0.0 s† | 🥈 1.5 s |
| **Conformance** | | | | | | |
| Acid3 score (out of 100) | 🥇 99 | 🥈 96 | 🥈 96 | 🥈 96 | 🥈 96 | 🥈 96 |
| HTML5test score (out of 555) | 6th · 432 | 🥇 521 | 5th · 513 | 🥇 521 | 4th · 515 | 🥇 521 |
| CSS3 Test (percent of CSS features recognised) | 6th · 47% | 🥇 73% | 4th · 68% | 🥇 73% | 4th · 68% | 🥇 73% |
| Web Platform Tests: DOM subset (subtests passed) | 6th · 12046 | 🥇 13763 | 🥇 13763 | 🥇 13763 | 🥇 13763 | 🥇 13763 |
| Web Platform Tests: WebRTC subset (subtests passed) | 🥈 263 | 🥉 220 | 🥇 265 | 🥉 220 | 6th · 192 | 🥉 220 |
| BrowserAudit (security tests passed) | 6th · 364 | 🥈 400 | 5th · 397 | 🥉 398 | 🥇 402 | 🥉 398 |
| Octane 2.0 JavaScript score | 5th · 6372 | 🥇 71596 | 4th · 50512 | 🥉 68228 | 51451† | 🥈 71065 |
| Speedometer 3.1 (runs per minute) | 5th · 1.5 | 🥇 22.9 | 4th · 15.2 | 🥉 17.2 | 15.2† | 🥈 22.0 |
| JetStream 3 (JavaScript and WebAssembly) | no result | 🥈 239.3 | 4th · 157.4 | 🥉 209.2 | 143.1† | 🥇 240.2 |
| MotionMark 1.3.2 (animation) | no result | 🥇 1332.4 | 4th · 835.1 | 🥉 1207.2 | no result | 🥈 1304.6 |
| Kraken 1.1 (Mozilla's JavaScript suite) | no result | 🥈 576 ms | 4th · 709 ms | 🥇 575 ms | 535 ms† | 🥉 577 ms |
| ARES-6 (newer JavaScript) | 5th · 92.4 ms | 🥇 11.9 ms | 4th · 20.3 ms | 🥉 13.2 ms | 10.2 ms† | 🥈 11.9 ms |
| badssl.com (servers with good and bad security, treated as they should be) | no result | 🥇 37 | 🥉 27 | no result | no result | 🥈 36 |
| Web Platform Tests: CSS subset (subtests passed) | 4th · 418 | 🥇 420 | 5th · 414 | 🥇 420 | 6th · 413 | 🥇 420 |
| Web Platform Tests: Content Security Policy subset (subtests passed) | 🥇 15 | 🥇 15 | 🥇 15 | 🥇 15 | 🥇 15 | 🥇 15 |
| Web Platform Tests: IndexedDB subset (subtests passed) | 6th · 172 | 🥇 173 | 🥇 173 | 🥇 173 | 🥇 173 | 🥇 173 |
| ECMA-262, the ECMAScript standard (one in ten of the tests of test262) | 5th · 96.55% | 🥈 99.48% | 🥇 99.67% | 🥈 99.48% | 6th · 79.65% | 🥈 99.48% |
| ES.Next (test262's tests of proposals at stage 3) | 5th · 30.47% | 🥉 32.71% | 🥇 56.59% | 🥉 32.71% | 6th · 5.29% | 🥈 33.65% |

### Popular sites

<picture><source media="(prefers-color-scheme: dark)" srcset="docs/sites-row-dark.svg"><img alt="Time gone by after each of the most popular sites, visited in a row, for each browser" src="docs/sites-row-light.svg"></picture>

<picture><source media="(prefers-color-scheme: dark)" srcset="docs/sites-within-dark.svg"><img alt="How many of the most popular sites each browser has loaded within a number of seconds" src="docs/sites-within-light.svg"></picture>

Each browser visits the sites of `bench/sites.txt` one after another in one session. A site has loaded without error if its server answered with a page rather than an error and something shows on it. These are live sites reached from a data centre, some of which turn robots away, so results move a little from run to run.

<details><summary>Sites that failed in Swish (21)</summary>

adobe.com (HTTP 403), epicgames.com (HTTP 403), reddit.com (HTTP 403), msn.com (crashed), webex.com (HTTP 403), vk.com (timed out), ebay.com (HTTP 403), medium.com (HTTP 403), sciencedirect.com (HTTP 403), oracle.com (HTTP 403), godaddy.com (HTTP 403), forbes.com (HTTP 403), cisco.com (HTTP 403), sourceforge.net (HTTP 403), researchgate.net (HTTP 403), namecheap.com (HTTP 403), canva.com (HTTP 403), ozon.ru (HTTP 403), reuters.com (HTTP 401), springer.com (HTTP 503), wsj.com (HTTP 401)

</details>

<details><summary>Browser versions tested, for each test</summary>

| Test | <img src="docs/logos/ours.png" width="20" alt=""> Swish | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | <img src="docs/logos/edge.png" width="20" alt=""> Edge | <img src="docs/logos/safari.png" width="20" alt=""> Safari | <img src="docs/logos/opera.png" width="20" alt=""> Opera | Date |
|---|---|---|---|---|---|---|---|
| Speed, memory and footprint (macOS) | 0.1.0 (7e366ff) | 159.0.8154.59 | 162.0 | 159.0.4402.55 | 27.2 | 142.0.6098.32 | 2027-01-02 |
| Speed, memory and footprint (Linux) | 0.1.0 (7e366ff) | 159.0.8154.112 | 162.0.1 | 159.0.4402.72 | not recorded | 143.0.6115.8 | 2027-01-02 |
| Speed, memory and footprint (Windows) | 0.1.0 (a1b69e5) | 159.0.8154.59 | 162.0 | 159.0.4402.55 | not recorded | 142.0.6098.63 | 2027-01-02 |
| Popular sites | 0.1.0 (710b3a7) | 159.0.8154.112 | 162.0.1 | 159.0.4402.72 | 27.2 | 143.0.0.0 | 2027-01-02 |
| Acid1 | 0.1.0 (7e366ff) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | 27.2 | 143.0.0.0 | 2027-01-02 |
| Acid2 | 0.1.0 (7e366ff) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | 27.2 | 143.0.0.0 | 2027-01-02 |
| Acid3 | 0.1.0 (7e366ff) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | 27.2 | 143.0.0.0 | 2027-01-02 |
| HTML5test | 0.1.0 (7e366ff) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | 27.2 | 143.0.0.0 | 2027-01-02 |
| CSS3 Test | 0.1.0 (7e366ff) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | 27.2 | 143.0.0.0 | 2027-01-02 |
| Octane 2.0 (Linux) | 0.1.0 (7e366ff) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | not recorded | 143.0.0.0 | 2027-01-02 |
| Octane 2.0 (macOS) | 0.1.0 (7e366ff) | 159.0.8154.59 | not recorded | not recorded | 27.2 | 142.0.0.0 | 2027-01-02 |
| Speedometer 3.1 (Linux) | 0.1.0 (7e366ff) | 159.0.8154.112 | 162.0.1 | 159.0.4402.72 | not recorded | 143.0.0.0 | 2027-01-02 |
| Speedometer 3.1 (macOS) | 0.1.0 (7e366ff) | 159.0.8154.59 | not recorded | not recorded | 27.2 | 142.0.0.0 | 2027-01-02 |
| Web Platform Tests: WebRTC | 0.1.0 (7e366ff) | 159.0.8154.112 | 162.0.1 | 159.0.4402.72 | 27.2 | 143.0.0.0 | 2027-01-02 |
| Web Platform Tests: DOM | 0.1.0 (7e366ff) | 159.0.8154.112 | 162.0.1 | 159.0.4402.72 | 27.2 | 143.0.0.0 | 2027-01-02 |
| BrowserAudit | 0.1.0 (7e366ff) | 159.0.8154.112 | 162.0.1 | 159.0.4402.72 | 27.2 | 143.0.0.0 | 2027-01-02 |
| JetStream 3 (Linux) | 0.1.0 (7e366ff) | 159.0.8154.112 | 162.0.1 | 159.0.4402.72 | not recorded | 143.0.0.0 | 2027-01-02 |
| JetStream 3 (macOS) | 0.1.0 (7e366ff) | 159.0.8154.59 | not recorded | not recorded | 27.2 | 142.0.0.0 | 2027-01-02 |
| MotionMark 1.3.2 (Linux) | 0.1.0 (7e366ff) | 159.0.8154.112 | 162.0.1 | 159.0.4402.72 | not recorded | 143.0.0.0 | 2027-01-02 |
| MotionMark 1.3.2 (macOS) | 0.1.0 (7e366ff) | 159.0.8154.59 | not recorded | not recorded | 27.2 | 142.0.0.0 | 2027-01-02 |
| Kraken 1.1 (Linux) | 0.1.0 (7e366ff) | 159.0.8154.112 | 162.0.1 | 159.0.4402.72 | not recorded | 143.0.0.0 | 2027-01-02 |
| Kraken 1.1 (macOS) | 0.1.0 (7e366ff) | 159.0.8154.59 | not recorded | not recorded | 27.2 | 142.0.0.0 | 2027-01-02 |
| ARES-6 (Linux) | 0.1.0 (7e366ff) | 159.0.8154.112 | 162.0.1 | 159.0.4402.72 | not recorded | 143.0.0.0 | 2027-01-02 |
| ARES-6 (macOS) | 0.1.0 (7e366ff) | 159.0.8154.59 | not recorded | not recorded | 27.2 | 142.0.0.0 | 2027-01-02 |
| badssl.com | 0.1.0 (7e366ff) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | not recorded | 143.0.0.0 | 2027-01-02 |
| Web Platform Tests: CSS | 0.1.0 (7e366ff) | 159.0.8154.112 | 162.0.1 | 159.0.4402.72 | 27.2 | 143.0.0.0 | 2027-01-02 |
| Web Platform Tests: CSP | 0.1.0 (7e366ff) | 159.0.8154.112 | 162.0.1 | 159.0.4402.72 | 27.2 | 143.0.0.0 | 2027-01-02 |
| Web Platform Tests: IndexedDB | 0.1.0 (7e366ff) | 159.0.8154.112 | 162.0.1 | 159.0.4402.72 | 27.2 | 143.0.0.0 | 2027-01-02 |
| ECMA-262 (test262) | 0.1.0 (7e366ff) | 159.0.8154.112 | 162.0.1 | 159.0.4402.72 | 27.2 | 143.0.0.0 | 2027-01-02 |
| ES.Next (test262, proposals at stage 3) | 0.1.0 (7e366ff) | 159.0.8154.112 | 162.0.1 | 159.0.4402.72 | 27.2 | 143.0.0.0 | 2027-01-02 |

</details>

### Feature events

🥇 has the feature, 🥈 has it partly, blank means not at all. There is no bronze in a feature event.

The 39 features that Swish and at least one other browser have in full are not events: they earn no medals and are left out of the table.

| Event | <img src="docs/logos/ours.png" width="20" alt=""> Swish | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | <img src="docs/logos/edge.png" width="20" alt=""> Edge | <img src="docs/logos/safari.png" width="20" alt=""> Safari | <img src="docs/logos/opera.png" width="20" alt=""> Opera | Notes |
|---|:---:|:---:|:---:|:---:|:---:|:---:|---|
| **HTML** | | | | | | | |
| HTML parsing with implied tags and error recovery | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: implied tags, the adoption agency and foster parenting; scripts run when the document has been read, not part way through |
| XML and XHTML documents | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: pages, frames and scripts; entities of the document's own DTD, style sheets, a folding tree, XPath; no XSLT, no Shift_JIS, EUC, Big5 or GBK |
| Frames (iframe, object) | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: frames of the same origin load, run scripts, scroll and are typed into; those of other origins are pages of their own, each on its own thread with its own script engine. sandbox, allow and Permissions-Policy, storage kept apart by the outermost site, window.frames and names, history shared with the page, see-through backgrounds. Left: documents of one origin on different threads cannot reach into each other, and frames do not scroll sideways |
| **CSS** | | | | | | | |
| Flexbox | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: rows, columns, wrapping, alignment, baselines, gaps, flexible and automatic least sizes, right to left; no vertical writing modes |
| Grid | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: named lines and areas, flexible and repeated tracks, dense packing, subgrids both ways, first and last baselines, children placed absolutely on lines, animated tracks; no vertical writing modes |
| Transforms, transitions, animations | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: transitions, @keyframes, element.animate() and 2D transforms; 3D ones are flattened |
| CSS Object Model (styleSheets, insertRule, getComputedStyle) | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: rules can be read, inserted and deleted; computed values for the properties the engine supports |
| Multi-column layout | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: columns by count and width, balanced, with gaps, rules, spanning boxes and breaks; the border of a box cut between columns is not carried on |
| Filters, blend modes and masks | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: every filter function, backdrop-filter, mix-blend-mode, one mask image or gradient; SVG filters, all their primitives, inside drawings but not on HTML elements |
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
| Session restore and reopening closed tabs | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: offered after a crash, done at every start by choice, and closed tabs and windows opened again, also after a restart; with where each tab has been, scrolling, zoom, history.state and what was typed where it is no secret, and loaded when first looked at. When the system is shut down with windows open it asks, even with the choice made; state that JSON cannot hold is not kept |
| Downloads and printing | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: files that are attachments or cannot be shown are kept in the Downloads folder under a name no file there has, as are links marked download; written to the disk as they come, of any size, with progress, pausing, resuming, cancelling and trying again at about:downloads (Ctrl+J), which opens files and their folders; the rest of one that was cut off is asked for where the server shows that it is the same; the folder can be chosen, or asked for each time; Ctrl+S saves the page, without what it brings in. PDF files are printed, with a panel for pages, copies, size, colour, sides and paper, or saved as PDF; web pages are not |
| Developer tools | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: a docked panel (F12) with a console that evaluates in the page, completes and opens objects; the DOM tree and the matched rules, both changed in place; forced :hover, :active and :focus; grid and flex overlays; requests with headers, what was sent and came back, a waterfall and copy as cURL; sources with colours and search; cookies and storage that can be edited; the page in a window of another size; and lanes of what its thread was busy with. No debugger with breakpoints, no profile by function, and nothing of WebSockets |
| Accessibility tree and screen-reader support |  | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 |  |
| Process sandboxing and site isolation |  | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 |  |
| Password manager and sync across devices |  | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 |  |
| Installable web apps (PWA) | 🥈 | 🥇 | 🥈 | 🥇 | 🥇 |  | Swish: installs from a manifest, with a window of its own, offline by its service worker, and a shortcut in the system's menu (tried on Windows only); no push, badges or notifications; Firefox: limited on desktop; Opera: not on desktop |
| Menus, context menu and page zoom | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: a menu bar worked by mouse or keyboard, a menu for the place under the other mouse button or in hand (links, pictures, frames, text and fields, with saving), which pages may replace with their own, zoom that lays the page out anew; no undo or spelling in the menus, and a page is saved without its pictures |
| **Graphics and media** | | | | | | | |
| JPEG, GIF, WebP, AVIF images | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: JPEG, WebP and GIF, moving ones too; no AVIF, and no moving WebP or PNG |
| SVG | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: inline and as images, styled by style sheets, with gradients, patterns, clipping, masks, markers, filters, text on a path, foreignObject, animation elements and the script interfaces; no vertical text |
| Canvas 2D and WebGL | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: canvas 2D; no WebGL |
| Audio and video playback | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 |  |
| GPU-accelerated compositing |  | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | We rasterise on the CPU |
| WebRTC | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: data channels, tried against Chrome: text and binary, ordered or not, over IPv4 with STUN; no camera, microphone or calls, no TURN relays |
| WebGPU |  | 🥇 | 🥈 | 🥇 | 🥇 | 🥇 | Firefox: shipped on some platforms only |
| Web Audio | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 |  |
| Built-in PDF viewer | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: pages, zoom, links, the outline, passwords, finding and copying text, in tabs and in frames; colours follow the profiles in the file; forms are filled in, saved with the file and printed, but one that is XFA only is said to need another program; scripts in a file are never run, so fields that are worked out by them stay as they are, and no form is sent |
| **Networking** | | | | | | | |
| HTTP/2 and HTTP/3 |  | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 |  |
| Device APIs (WebUSB, Web Serial, Web Bluetooth) |  | 🥇 |  | 🥇 |  | 🥇 | Firefox and Safari do not implement these |
| Proxy and custom certificate settings | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: --proxy or the usual environment variables name an HTTP proxy (the machine itself is reached directly), --ca-file adds certificates to trust, and both can be set on the settings page; no SOCKS or automatic configuration, and WebSockets go direct |

### Only in Swish

None of the other browsers has these in full. With nobody to compete against they are not events, and earn no medals.

- **Single self-contained executable**
- **No telemetry, accounts or background services** (The others collect telemetry by default)
- **Engine written in a memory-safe language** (The others are mostly C++ with some Rust components; partly so in Chrome, Firefox, Edge and Opera)
- **Starts in under 100 ms** (Measured in the launch benchmarks above)
- **Runs as a single process** (The others start several helper processes)
- **Builds from source in minutes with one command** (cargo build; the others need hours and a large toolchain; partly so in Firefox)

The Swish column is kept in step with the code by hand; the other feature columns are curated and may lag their latest releases. The others are complete browsers with JIT-compiling JavaScript engines, GPU compositors and sandboxes, so they do far more work at start-up than this engine does yet: the speed and memory medals will get harder to keep as features land. Generated by `scripts/podium.py`.

<!-- podium:end -->

<!-- engines:start -->

## Brio among the JavaScript engines

**Brio is at place 7 with a score of 3,768**, among the engines of the [JavaScript engines zoo](https://zoo.js.org/), by the zoo's [own tests](https://github.com/ivankra/javascript-zoo). These are the first 10 of 51.

| Place | Engine | Written in | JIT | Score | ES1–ES5 | ES6 | ES2016+ |
|---:|---|---|:---:|---:|---:|---:|---:|
| 1 | [V8](https://v8.dev/) | C++ | ✓ | 47,285 | 100% | 98% | 100% |
| 2 | [JavaScriptCore](https://trac.webkit.org/wiki/JavaScriptCore) | C++ | ✓ | 45,366 | 100% | 100% | 100% |
| 3 | [ChakraCore / Chakra Edge](https://github.com/chakra-core/ChakraCore.git) ¹ | C++ | ✓ | 30,263 | 100% | 96% | 50% |
| 4 | [SpiderMonkey](https://spidermonkey.dev/) | C++ | ✓ | 19,782 | 100% | 98% | 100% |
| 5 | [GraalJS](https://www.graalvm.org/javascript/) | Java | ✓ | 11,531 | 100% | 98% | 100% |
| 6 | JScript9 / Chakra | C++ | ✓ | 4,324 | 99% | 11% | 2% |
| **7** | <img src="docs/logos/brio.png" width="18" alt=""> **Brio** | **Rust** |  | **3,768** | **100%** | **98%** | **100%** |
| 8 | [Nashorn](https://openjdk.org/projects/nashorn/) | Java | ✓ | 3,761 | 99% | 30% | 3% |
| 9 | [iv / lv5](https://github.com/Constellation/iv.git) | C++ | ✓ | 3,251 | 98% | 16% | 1% |
| 10 | [Hermes V1](https://hermesengine.dev/) | C++ |  | 2,432 | 98% | 90% | 81% |

The score is that of the V8 benchmark suite, version 7; higher is better, and the fastest engine has 47,285. Those of the others are the zoo's, from its own machine. Brio's is measured by CI and put on the same scale with QuickJS-NG, which runs next to it: Brio got 4,424 there and QuickJS-NG 1,102, which has 939 in the zoo. Engines with a tick under JIT compile scripts to machine code; the others interpret them. The last columns are the shares of the zoo's conformance tests passed.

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
| **1** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **100.00%** | **yes** |
| 1 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 100.00% | yes |
| 1 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 100.00% | yes |
| 1 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 100.00% | yes |
| 5 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 97.76% | yes |
| 6 | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 17.32% | no |

<a id="rank-acid2"></a>

**Acid2**

| Place | Browser | Pixels as in Chrome's picture | Passes |
|---:|---|---:|---:|
| **1** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **100.00%** | **yes** |
| 1 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 100.00% | yes |
| 1 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 100.00% | yes |
| 1 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 100.00% | yes |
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
| **6** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **432** |

<a id="rank-css3test"></a>

**CSS3 Test**

| Place | Browser | CSS features recognised |
|---:|---|---:|
| 1 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 73% |
| 1 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 73% |
| 1 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 73% |
| 4 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 68% |
| 4 | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 68% |
| **6** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **47%** |

<a id="rank-wpt-dom"></a>

**Web Platform Tests: DOM**

| Place | Browser | Subtests passed |
|---:|---|---:|
| 1 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 13763 |
| 1 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 13763 |
| 1 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 13763 |
| 1 | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 13763 |
| 1 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 13763 |
| **6** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **12046** |

<a id="rank-wpt-css"></a>

**Web Platform Tests: CSS**

| Place | Browser | Subtests passed |
|---:|---|---:|
| 1 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 420 |
| 1 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 420 |
| 1 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 420 |
| **4** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **418** |
| 5 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 414 |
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
| **2** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **263** |
| 3 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 220 |
| 3 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 220 |
| 3 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 220 |
| 6 | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 192 |

<a id="rank-browseraudit"></a>

**BrowserAudit**

| Place | Browser | Security tests passed |
|---:|---|---:|
| 1 | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 402 |
| 2 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 400 |
| 3 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 398 |
| 3 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 398 |
| 5 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 397 |
| **6** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **364** |

<a id="rank-badssl"></a>

**badssl.com**

| Place | Browser | Servers treated as they should be |
|---:|---|---:|
| 1 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 37 |
| 2 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 36 |
| 3 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 27 |
| **–** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **no result** |
| – | <img src="docs/logos/edge.png" width="20" alt=""> Edge | no result |
| – | <img src="docs/logos/safari.png" width="20" alt=""> Safari | no result |

<a id="rank-es262"></a>

**ECMA-262 (test262)**

| Place | Browser | Tests passed |
|---:|---|---:|
| 1 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 99.67% |
| 2 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 99.48% |
| 2 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 99.48% |
| 2 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 99.48% |
| **5** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **96.55%** |
| 6 | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 79.65% |

<a id="rank-esnext"></a>

**ES.Next (test262, proposals at stage 3)**

| Place | Browser | Tests passed |
|---:|---|---:|
| 1 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 56.59% |
| 2 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 33.65% |
| 3 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 32.71% |
| 3 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 32.71% |
| **5** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **30.47%** |
| 6 | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 5.29% |

### Benchmark suites

These depend on how fast the machine is, so there is a table for each: Linux, and a Mac, which is the only place Safari runs. Each ranks the browsers that were run on that machine; a figure in one is not to be held against a figure in the other.

<a id="rank-octane"></a>

**Octane 2.0 on Linux**

| Place | Browser | Score |
|---:|---|---:|
| 1 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 71596 |
| 2 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 71065 |
| 3 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 68228 |
| 4 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 50512 |
| **5** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **6372** |

**Octane 2.0 on a Mac**

| Place | Browser | Score |
|---:|---|---:|
| 1 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 57721 |
| 2 | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 51451 |
| 3 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 49213 |
| **4** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **5169** |

<a id="rank-speedometer"></a>

**Speedometer 3.1 on Linux**

| Place | Browser | Runs per minute |
|---:|---|---:|
| 1 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 22.9 |
| 2 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 22.0 |
| 3 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 17.2 |
| 4 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 15.2 |
| **5** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **1.5** |

**Speedometer 3.1 on a Mac**

| Place | Browser | Runs per minute |
|---:|---|---:|
| 1 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 23.2 |
| 2 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 22.4 |
| 3 | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 15.2 |
| **4** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **1.5** |

<a id="rank-jetstream"></a>

**JetStream 3 on Linux**

| Place | Browser | Score |
|---:|---|---:|
| 1 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 240.2 |
| 2 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 239.3 |
| 3 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 209.2 |
| 4 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 157.4 |
| **–** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **no result** |

**JetStream 3 on a Mac**

| Place | Browser | Score |
|---:|---|---:|
| 1 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 195.6 |
| 2 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 176.9 |
| 3 | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 143.1 |
| **–** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **no result** |

<a id="rank-motionmark"></a>

**MotionMark 1.3.2 on Linux**

| Place | Browser | Score |
|---:|---|---:|
| 1 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 1332.4 |
| 2 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 1304.6 |
| 3 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 1207.2 |
| 4 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 835.1 |
| **–** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **no result** |

**MotionMark 1.3.2 on a Mac**

| Place | Browser | Score |
|---:|---|---:|
| 1 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 411.5 |
| 2 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 187.3 |
| **–** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **no result** |
| – | <img src="docs/logos/safari.png" width="20" alt=""> Safari | no result |

<a id="rank-kraken"></a>

**Kraken 1.1 on Linux**

| Place | Browser | Time |
|---:|---|---:|
| 1 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 575 ms |
| 2 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 576 ms |
| 3 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 577 ms |
| 4 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 709 ms |
| **–** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **no result** |

**Kraken 1.1 on a Mac**

| Place | Browser | Time |
|---:|---|---:|
| 1 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 524 ms |
| 2 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 532 ms |
| 3 | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 535 ms |
| **–** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **no result** |

<a id="rank-ares6"></a>

**ARES-6 on Linux**

| Place | Browser | Time |
|---:|---|---:|
| 1 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 11.9 ms |
| 2 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 11.9 ms |
| 3 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 13.2 ms |
| 4 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 20.3 ms |
| **5** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **92.4 ms** |

**ARES-6 on a Mac**

| Place | Browser | Time |
|---:|---|---:|
| 1 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 9.7 ms |
| 2 | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 10.2 ms |
| 3 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 12.9 ms |
| **4** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **75.0 ms** |

### Speed, memory and size

**Speed**

| Place | Browser | Median | Fastest | Slowest |
|---:|---|---:|---:|---:|
| **1** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **58 ms** | **9 ms** | **209 ms** |
| 2 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 1425 ms | 432 ms | 2035 ms |
| 3 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 1617 ms | 856 ms | 2961 ms |
| 4 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 1730 ms | 621 ms | 3184 ms |
| – | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 10223 ms† | 9627 ms | 10574 ms |
| – | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 1481 ms† | 506 ms | 2419 ms |

The time from launching the browser to the pixels of a page, over the 14 benchmark pages on each system (Linux, Windows, macOS): the median of them, and the fastest and the slowest. Each page has its own row in the measured events above.

**Start-up**

| Place | Browser | Mean | Fastest | Slowest |
|---:|---|---:|---:|---:|
| **1** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **136 ms** | **38 ms** | **914 ms** |
| 2 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 561 ms | 345 ms | 945 ms |
| 3 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 609 ms | 286 ms | 2188 ms |
| 4 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 729 ms | 342 ms | 1118 ms |
| 5 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 1573 ms | 1069 ms | 2762 ms |
| 6 | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 2988 ms | 2803 ms | 3053 ms |

The time from launching the browser as its user does, with a new profile, to its window being on the screen, over the systems (Linux, Windows, macOS). No page is asked for and no picture is taken, so every browser is measured the same way.

**Memory**

| Place | Browser | Median | Least | Most |
|---:|---|---:|---:|---:|
| **1** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **33 MB** | **5 MB** | **121 MB** |
| 2 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 198 MB | 148 MB | 303 MB |
| 3 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 222 MB | 178 MB | 266 MB |
| 4 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 241 MB | 215 MB | 331 MB |
| 5 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 295 MB | 188 MB | 419 MB |
| – | <img src="docs/logos/safari.png" width="20" alt=""> Safari | not measured |  |  |

The most memory unique to the process tree while showing each of the same pages.

<a id="rank-size"></a>

**Install size**

| Place | Browser | Mean | Smallest | Largest |
|---:|---|---:|---:|---:|
| **1** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **21.5 MB** | **19 MB** | **24 MB** |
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
| 3 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 10 |
| 4 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 12 |
| 5 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 15 |
| – | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 4† |

**CPU time to show the 55,000-node document**

| Place | Browser | CPU time |
|---:|---|---:|
| **1** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **117 ms** |
| 2 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 1656 ms |
| 3 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 1807 ms |
| 4 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 2373 ms |
| – | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 68923 ms† |
| – | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 2287 ms† |

**Disk written by a first run (new profile)**

| Place | Browser | Written |
|---:|---|---:|
| **1** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **0.0 MB** |
| 2 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 2.9 MB |
| 3 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 5.6 MB |
| 4 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 14.8 MB |
| – | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 0.0 MB† |
| – | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 7.4 MB† |

**Sites loaded without an error (of the 100 most popular)**

| Place | Browser | Sites |
|---:|---|---:|
| 1 | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 100 |
| 2 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 84 |
| **3** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **79** |
| 4 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 72 |
| 5 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 71 |
| 6 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 69 |

**Most sites in a row without an error**

| Place | Browser | Sites in a row |
|---:|---|---:|
| 1 | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 100 |
| **2** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **22** |
| 2 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 22 |
| 4 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 16 |
| 5 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 13 |
| 5 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 13 |

**Median time to load a site (67 that all of them loaded)**

| Place | Browser | Median time |
|---:|---|---:|
| 1 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 1.5 s |
| 2 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 1.5 s |
| 3 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 1.7 s |
| 4 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 1.8 s |
| **5** | <img src="docs/logos/ours.png" width="20" alt=""> **Swish** | **2.0 s** |
| – | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 0.0 s† |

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

`about:extensions` (File, Extensions) does the same by hand: it says what each may do, turns it on and off, adds
and removes. So far an extension's content scripts and styles run on the
pages its match patterns cover, with `chrome.*` / `browser.*` `storage`, `i18n` and `runtime.getURL`;
background scripts, toolbar buttons and request blocking are still to come (see [ROADMAP.md](ROADMAP.md)).

The window has a menu bar (File, Edit, View, History, Bookmarks, Help): press a title, or `Alt` or `F10` and then the arrow
keys, `Enter` and `Esc`; `Alt` with a letter (`F`, `E`, `V`, `S`, `B`, `H`) opens one menu. Each entry names its key, and what cannot be done just now is grey. The other mouse button opens a
menu for the place on the page (back, forward, reload, the link there, copy, and cut and paste in a field) or for the address field.

In the window: `Ctrl+L` focuses the address bar, `Ctrl+T` / `Ctrl+W` open and close tabs, `Ctrl+N` opens a new window and `Ctrl+Shift+N` a private one, `Ctrl+Tab`
switches between them, `Alt+Left` / `Alt+Right` go back and forward, `F5`
reloads, `Ctrl+D` bookmarks the page, `Ctrl+Shift+B` shows the bookmarks bar, `Ctrl+Shift+O` and `Ctrl+H` show bookmarks and history, `Ctrl+Shift+T` opens the last closed tab again, `F9` shows only the article of a page, `Ctrl+O` opens a file, `Ctrl++` / `Ctrl+-` / `Ctrl+0` (or `Ctrl` and the wheel) make the page larger, smaller or its own size (the address field says how much while it is not 100%), `Ctrl+X` / `Ctrl+C` / `Ctrl+V` / `Ctrl+A` cut, copy, paste and select all in a field of the page, the address field or the find bar, `Ctrl+F` finds text in the page (`Enter` and `Shift+Enter` go from place to place), and the mouse wheel, arrow keys, `PageUp` / `PageDown`, `Home` and `End` scroll.

`F12` (or `Ctrl+Shift+I`) opens the developer tools under the page. The **Console** shows what the page
logs and what goes wrong in its scripts, with the file and line, and works out what is typed on its
last line in the page, offering how a name may go on (`Up` and `Down` bring back what was asked before).
Objects open to show what is in them, and what is shown can be chosen by kind and by words. **Elements**
shows the document as a tree that opens and closes; the element chosen there is marked on the page, margin,
border, padding and content, with the lines and gaps of a grid or flex container. Beside the tree are the
rules that speak of it (those overridden struck through), its computed style and its box. A double press
changes a tag, an attribute or a text where it stands, a press a declaration; the box before one turns it
off, and `:hover`, `:active` and `:focus` can be forced. `Ctrl+Shift+C`, or the ring at the end of the bar,
picks an element by pointing at it in the page. **Network** lists the requests made from when the
tools were first opened (`F5` to see a page's from the start) beside a waterfall, by kind or by words of the
address; one that is chosen shows its headers, what was sent, what came back and its timing, and can be copied
as a `curl` command. **Sources** shows the page's scripts and stylesheets in colours (`Ctrl+F` searches one,
`Ctrl+Shift+F` all of them, `Ctrl+G` goes to a line), **Storage** its cookies and its local and session storage,
to be changed, added to and taken away, and **Timings** what the page's thread was busy with. The small screen in
the bar shows the page as in a window of another size. There is no debugger yet. `--devtools[=PANE]` opens the
window with the tools showing.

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
