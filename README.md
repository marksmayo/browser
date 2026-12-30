# <img src="docs/logos/ours.png" width="40" alt=""> Swish

<!-- badges:start -->
[![CI](https://github.com/marksmayo/browser/actions/workflows/ci.yml/badge.svg)](https://github.com/marksmayo/browser/actions/workflows/ci.yml)
[![license: MIT](https://img.shields.io/badge/license-MIT-blue)](LICENSE)
[![platforms: Windows | macOS | Linux](https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux-555)](https://github.com/marksmayo/browser/actions/workflows/ci.yml)
[![engine: Gliss, from scratch](https://img.shields.io/badge/engine-Gliss%2C%20from%20scratch-6a4be0)](ROADMAP.md)
[![JavaScript: Brio, from scratch](https://img.shields.io/badge/JavaScript-Brio%2C%20from%20scratch-f2664f)](#brio-among-the-javascript-engines)
[![Last commit](https://img.shields.io/github/last-commit/marksmayo/browser)](https://github.com/marksmayo/browser/commits/main)

[![Acid1: pass](https://img.shields.io/badge/Acid1-pass-brightgreen)](#podium)
[![Acid2: pass](https://img.shields.io/badge/Acid2-pass-brightgreen)](#podium)
[![Acid3: 100/100](https://img.shields.io/badge/Acid3-100%2F100-brightgreen)](#podium)
[![HTML5test: 321/555](https://img.shields.io/badge/HTML5test-321%2F555-yellow)](#podium)
[![CSS3 Test: 35% (best: 73%)](https://img.shields.io/badge/CSS3%20Test-35%25%20%28best%3A%2073%25%29-yellow)](#podium)
[![WPT DOM: 2,957 (best: 13,763)](https://img.shields.io/badge/WPT%20DOM-2%2C957%20%28best%3A%2013%2C763%29-orange)](#podium)
[![WPT CSS: 226 (best: 420)](https://img.shields.io/badge/WPT%20CSS-226%20%28best%3A%20420%29-yellow)](#podium)
[![WPT WebRTC: does not finish yet](https://img.shields.io/badge/WPT%20WebRTC-does%20not%20finish%20yet-lightgrey)](#podium)
[![WPT CSP: 5 (best: 15)](https://img.shields.io/badge/WPT%20CSP-5%20%28best%3A%2015%29-orange)](#podium)
[![WPT IndexedDB: 172 (best: 173)](https://img.shields.io/badge/WPT%20IndexedDB-172%20%28best%3A%20173%29-yellowgreen)](#podium)
[![BrowserAudit: 256 (best: 399)](https://img.shields.io/badge/BrowserAudit-256%20%28best%3A%20399%29-yellow)](#podium)
[![badssl.com: does not finish yet](https://img.shields.io/badge/badssl.com-does%20not%20finish%20yet-lightgrey)](#podium)
[![Speedometer 3.1: does not finish yet](https://img.shields.io/badge/Speedometer%203.1-does%20not%20finish%20yet-lightgrey)](#podium)
[![JetStream 3: does not finish yet](https://img.shields.io/badge/JetStream%203-does%20not%20finish%20yet-lightgrey)](#podium)
[![MotionMark 1.3.2: does not finish yet](https://img.shields.io/badge/MotionMark%201.3.2-does%20not%20finish%20yet-lightgrey)](#podium)
[![Octane 2.0: does not finish yet](https://img.shields.io/badge/Octane%202.0-does%20not%20finish%20yet-lightgrey)](#podium)
[![Kraken 1.1: does not finish yet](https://img.shields.io/badge/Kraken%201.1-does%20not%20finish%20yet-lightgrey)](#podium)
[![ARES-6: does not finish yet](https://img.shields.io/badge/ARES--6-does%20not%20finish%20yet-lightgrey)](#podium)
[![JS engines zoo: #8, 3,308 (best: 47,285)](https://img.shields.io/badge/JS%20engines%20zoo-%238%2C%203%2C308%20%28best%3A%2047%2C285%29-orange)](#brio-among-the-javascript-engines)
[![ES1 to ES5: 100%](https://img.shields.io/badge/ES1%20to%20ES5-100%25-brightgreen)](#brio-among-the-javascript-engines)
[![ES6: 98.1%](https://img.shields.io/badge/ES6-98.1%25-yellowgreen)](#brio-among-the-javascript-engines)
[![ES2016+: 100%](https://img.shields.io/badge/ES2016%2B-100%25-brightgreen)](#brio-among-the-javascript-engines)
[![coverage: 73%](https://img.shields.io/badge/coverage-73%25-yellowgreen)](#results)
[![install size: 9.8 MB](https://img.shields.io/badge/install%20size-9.8%20MB-informational)](#podium)

[![lines of code: 64,387](https://img.shields.io/badge/lines%20of%20code-64%2C387-informational)](https://github.com/marksmayo/browser)
[![Rust: 55,448](https://img.shields.io/badge/Rust-55%2C448-dea584?logo=rust&logoColor=white)](https://github.com/marksmayo/browser/search?l=Rust)
[![JavaScript: 6,732](https://img.shields.io/badge/JavaScript-6%2C732-f1e05a?logo=javascript&logoColor=white)](https://github.com/marksmayo/browser/search?l=JavaScript)
[![Python: 1,896](https://img.shields.io/badge/Python-1%2C896-3572a5?logo=python&logoColor=white)](https://github.com/marksmayo/browser/search?l=Python)
[![YAML: 308](https://img.shields.io/badge/YAML-308-cb171e?logo=yaml&logoColor=white)](https://github.com/marksmayo/browser/search?l=YAML)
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

<p align="center"><img alt="1. Chrome, 54 gold; 2. Edge, 50 gold; 3. Safari, 47 gold; 4. Opera, 46 gold; 5. Firefox, 43 gold; 6. Swish, 39 gold" src="docs/podium.svg" width="860"></p>

| Place | Browser | 🥇 Gold | 🥈 Silver | 🥉 Bronze | Total |
|---:|---|---:|---:|---:|---:|
| 1 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 54 | 33 | 4 | 91 |
| 2 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 50 | 11 | 1 | 62 |
| 3 | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 47 | 2 | 0 | 49 |
| 4 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 46 | 4 | 2 | 52 |
| 5 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 43 | 12 | 34 | 89 |
| 6 | <img src="docs/logos/ours.png" width="20" alt=""> Swish | 39 | 19 | 2 | 60 |

Placings count the medals of every event on this page, ordered by golds, then silvers, then bronzes. Where they come from (🥇 / 🥈 / 🥉):

| Events | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | <img src="docs/logos/edge.png" width="20" alt=""> Edge | <img src="docs/logos/safari.png" width="20" alt=""> Safari | <img src="docs/logos/opera.png" width="20" alt=""> Opera | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | <img src="docs/logos/ours.png" width="20" alt=""> Swish |
|---|:---:|:---:|:---:|:---:|:---:|:---:|
| Speed | 0 / 14 / 0 | 0 / 0 / 0 | 0 / 0 / 0 | 0 / 0 / 0 | 0 / 0 / 14 | 14 / 0 / 0 |
| Memory | 0 / 12 / 2 | 0 / 0 / 0 | 0 / 0 / 0 | 0 / 0 / 0 | 0 / 2 / 12 | 14 / 0 / 0 |
| Footprint | 0 / 2 / 1 | 0 / 0 / 1 | 0 / 0 / 0 | 0 / 0 / 1 | 0 / 2 / 1 | 4 / 0 / 0 |
| Popular sites | 1 / 0 / 0 | 0 / 1 / 0 | 2 / 0 / 0 | 0 / 0 / 0 | 0 / 2 / 1 | 0 / 0 / 2 |
| Conformance | 12 / 3 / 1 | 8 / 8 / 0 | 4 / 1 / 0 | 7 / 1 / 1 | 4 / 1 / 6 | 1 / 0 / 0 |
| Features | 41 / 2 / 0 | 42 / 2 / 0 | 41 / 1 / 0 | 39 / 3 / 0 | 39 / 5 / 0 | 6 / 19 / 0 |
| **All events** | **54 / 33 / 4** | **50 / 11 / 1** | **47 / 2 / 0** | **46 / 4 / 2** | **43 / 12 / 34** | **39 / 19 / 2** |

### Measured events

Ranked on results from the CI run (Linux, Windows, macOS; averaged where an event ran on more than one system). Lower is better for time, memory and size; higher is better for scores. Popular sites and conformance run on Linux, but Safari only exists on a Mac, and it and Opera are run there: † marks a result that depends on the speed of that other machine, which is shown but earns no medal. Safari and Opera cannot be told to load a page and write a picture of it from the command line, which is how speed and memory are measured; Safari's engine is part of macOS, so its size cannot be told apart.

| Event | <img src="docs/logos/ours.png" width="20" alt=""> Swish | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | <img src="docs/logos/edge.png" width="20" alt=""> Edge | <img src="docs/logos/safari.png" width="20" alt=""> Safari | <img src="docs/logos/opera.png" width="20" alt=""> Opera |
|---|---:|---:|---:|---:|---:|---:|
| **Speed** | | | | | | |
| Launch to pixels: blank page | 🥇 19 ms | 🥈 1205 ms | 🥉 1556 ms | 1778 ms | not measured | not measured |
| Launch to pixels: long article | 🥇 29 ms | 🥈 1196 ms | 🥉 1515 ms | 1884 ms | not measured | not measured |
| Launch to pixels: 1,500-row table | 🥇 61 ms | 🥈 1233 ms | 🥉 1568 ms | 2064 ms | not measured | not measured |
| Launch to pixels: 600 floats | 🥇 26 ms | 🥈 1171 ms | 🥉 1520 ms | 1816 ms | not measured | not measured |
| Launch to pixels: deeply nested boxes | 🥇 21 ms | 🥈 1169 ms | 🥉 1527 ms | 1881 ms | not measured | not measured |
| Launch to pixels: 55,000-node document | 🥇 105 ms | 🥈 1320 ms | 🥉 1852 ms | 2227 ms | not measured | not measured |
| Launch to pixels: 3,000 rows built by JavaScript | 🥇 128 ms | 🥈 1173 ms | 🥉 1476 ms | 1841 ms | not measured | not measured |
| Launch to pixels: 1,500 style rules on 4,000 elements | 🥇 106 ms | 🥈 1222 ms | 🥉 1779 ms | 1932 ms | not measured | not measured |
| Launch to pixels: 1,500 overlapping positioned boxes | 🥇 26 ms | 🥈 1224 ms | 🥉 1562 ms | 1794 ms | not measured | not measured |
| Launch to pixels: 18,000 inline spans and links | 🥇 85 ms | 🥈 1450 ms | 🥉 1711 ms | 2057 ms | not measured | not measured |
| Launch to pixels: 200 PNG images | 🥇 37 ms | 🥈 1261 ms | 🥉 1528 ms | 1802 ms | not measured | not measured |
| Launch to pixels: 1,200 form controls | 🥇 26 ms | 🥈 1269 ms | 🥉 1562 ms | 1751 ms | not measured | not measured |
| Launch to pixels: JavaScript computation (sieve, sort, strings, JSON) | 🥇 105 ms | 🥈 1111 ms | 🥉 1517 ms | 1727 ms | not measured | not measured |
| Launch to pixels: DOM queries and updates from JavaScript | 🥇 121 ms | 🥈 1155 ms | 🥉 1308 ms | 1712 ms | not measured | not measured |
| **Memory** | | | | | | |
| Peak memory: blank page | 🥇 9 MB | 🥈 166 MB | 🥉 189 MB | 237 MB | not measured | not measured |
| Peak memory: long article | 🥇 19 MB | 🥈 188 MB | 🥉 194 MB | 255 MB | not measured | not measured |
| Peak memory: 1,500-row table | 🥇 41 MB | 🥉 284 MB | 🥈 219 MB | 370 MB | not measured | not measured |
| Peak memory: 600 floats | 🥇 15 MB | 🥈 178 MB | 🥉 196 MB | 254 MB | not measured | not measured |
| Peak memory: deeply nested boxes | 🥇 15 MB | 🥈 181 MB | 🥉 225 MB | 256 MB | not measured | not measured |
| Peak memory: 55,000-node document | 🥇 82 MB | 🥉 260 MB | 🥈 255 MB | 325 MB | not measured | not measured |
| Peak memory: 3,000 rows built by JavaScript | 🥇 58 MB | 🥈 212 MB | 🥉 231 MB | 288 MB | not measured | not measured |
| Peak memory: 1,500 style rules on 4,000 elements | 🥇 44 MB | 🥈 214 MB | 🥉 228 MB | 294 MB | not measured | not measured |
| Peak memory: 1,500 overlapping positioned boxes | 🥇 13 MB | 🥈 184 MB | 🥉 205 MB | 256 MB | not measured | not measured |
| Peak memory: 18,000 inline spans and links | 🥇 69 MB | 🥈 226 MB | 🥉 233 MB | 300 MB | not measured | not measured |
| Peak memory: 200 PNG images | 🥇 15 MB | 🥈 181 MB | 🥉 201 MB | 253 MB | not measured | not measured |
| Peak memory: 1,200 form controls | 🥇 19 MB | 🥈 187 MB | 🥉 216 MB | 262 MB | not measured | not measured |
| Peak memory: JavaScript computation (sieve, sort, strings, JSON) | 🥇 33 MB | 🥈 173 MB | 🥉 194 MB | 247 MB | not measured | not measured |
| Peak memory: DOM queries and updates from JavaScript | 🥇 39 MB | 🥈 190 MB | 🥉 225 MB | 268 MB | not measured | not measured |
| **Footprint** | | | | | | |
| Install size | 🥇 9.8 MB | 578.8 MB | 🥈 401.7 MB | 938.0 MB | not measured | 🥉 479.0 MB |
| Processes started to show one page | 🥇 1 | 🥉 12 | 🥈 7 | 15 | not measured | not measured |
| CPU time to show the 55,000-node document | 🥇 92 ms | 🥈 1941 ms | 🥉 2595 ms | 2864 ms | not measured | not measured |
| Disk written by a first run (new profile) | 🥇 0.0 MB | 🥈 2.9 MB | 14.3 MB | 🥉 5.6 MB | not measured | not measured |
| **Popular sites** | | | | | | |
| Sites loaded without an error (of the 100 most popular) | 🥉 79 | 70 | 🥈 86 | 70 | 🥇 100 | 70 |
| Most sites in a row without an error | 🥉 22 | 13 | 🥈 30 | 13 | 🥇 100 | 16 |
| Median time to load a site (65 that all of them loaded) | 2.9 s | 🥇 1.3 s | 🥉 1.5 s | 🥈 1.4 s | 0.0 s† | 1.7 s† |
| **Conformance** | | | | | | |
| Acid3 score (out of 100) | 🥇 100 | 🥈 96 | 🥈 96 | 🥈 96 | 🥈 96 | 🥈 96 |
| HTML5test score (out of 555) | 321 | 🥇 521 | 513 | 🥇 521 | 515 | 🥇 521 |
| CSS3 Test (percent of CSS features recognised) | 35% | 🥇 73% | 68% | 🥇 73% | 68% | 🥇 73% |
| Web Platform Tests: DOM subset (subtests passed) | 2957 | 🥇 13763 | 🥇 13763 | 🥇 13763 | 🥇 13763 | 🥇 13763 |
| Web Platform Tests: WebRTC subset (subtests passed) | no result | 🥈 220 | 🥇 265 | 🥈 220 | 192 | 204 |
| BrowserAudit (security tests passed) | 256 | 🥉 398 | 396 | 🥈 399 | 🥇 402 | 🥉 398 |
| Octane 2.0 JavaScript score | no result | 🥇 69709 | 🥉 48297 | 🥈 65955 | 47377† | 48443† |
| Speedometer 3.1 (runs per minute) | no result | 🥇 18.2 | 🥉 12.2 | 🥈 14.1 | 11.9† | 17.2† |
| JetStream 3 (JavaScript and WebAssembly) | no result | 🥇 156.2 | 🥉 102.1 | 🥈 145.9 | 143.0† | 153.6† |
| MotionMark 1.3.2 (animation) | no result | 🥇 1428.4 | 🥉 1012.8 | 🥈 1288.6 | no result | 298.0† |
| Kraken 1.1 (Mozilla's JavaScript suite) | no result | 🥈 637 ms | 🥉 750 ms | 🥇 622 ms | 508 ms† | 618 ms† |
| ARES-6 (newer JavaScript) | no result | 🥇 12.3 ms | 🥉 20.0 ms | 🥈 13.7 ms | 10.4 ms† | 13.3 ms† |
| badssl.com (servers with good and bad security, treated as they should be) | no result | 🥇 37 | 29 | 🥇 37 | no result | 🥇 37 |
| Web Platform Tests: CSS subset (subtests passed) | 226 | 🥇 420 | 414 | 🥇 420 | 413 | 🥇 420 |
| Web Platform Tests: Content Security Policy subset (subtests passed) | 5 | 🥇 15 | 🥇 15 | 🥇 15 | 🥇 15 | 🥇 15 |
| Web Platform Tests: IndexedDB subset (subtests passed) | 172 | 🥇 173 | 🥇 173 | 🥇 173 | 🥇 173 | 🥇 173 |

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
| Speed, memory and footprint (macOS) | 0.1.0 (7e943c0) | 159.0.8154.59 | 162.0 | 159.0.4402.55 | not recorded | 142.0.6098.32 | 2026-12-30 |
| Speed, memory and footprint (Linux) | 0.1.0 (7e943c0) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | not recorded | 143.0.6115.8 | 2026-12-30 |
| Speed, memory and footprint (Windows) | 0.1.0 (7e943c0) | 159.0.8154.59 | 162.0 | 159.0.4402.55 | not recorded | 142.0.6098.63 | 2026-12-30 |
| Popular sites | 0.1.0 (7afcd26) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | 27.2 | 142.0.0.0 | 2026-12-30 |
| Acid1 | 0.1.0 (7e943c0) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | 27.2 | 142.0.0.0 | 2026-12-30 |
| Acid2 | 0.1.0 (7e943c0) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | 27.2 | 142.0.0.0 | 2026-12-30 |
| Acid3 | 0.1.0 (7e943c0) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | 27.2 | 142.0.0.0 | 2026-12-30 |
| HTML5test | 0.1.0 (7e943c0) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | 27.2 | 142.0.0.0 | 2026-12-30 |
| CSS3 Test | 0.1.0 (7e943c0) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | 27.2 | 142.0.0.0 | 2026-12-30 |
| Octane 2.0 | 0.1.0 (7e943c0) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | 27.2 | 142.0.0.0 | 2026-12-30 |
| Speedometer 3.1 | 0.1.0 (7e943c0) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | 27.2 | 142.0.0.0 | 2026-12-30 |
| Web Platform Tests: WebRTC | 0.1.0 (7e943c0) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | 27.2 | 142.0.0.0 | 2026-12-30 |
| Web Platform Tests: DOM | 0.1.0 (7e943c0) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | 27.2 | 142.0.0.0 | 2026-12-30 |
| BrowserAudit | 0.1.0 (7e943c0) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | 27.2 | 142.0.0.0 | 2026-12-30 |
| JetStream 3 | 0.1.0 (7e943c0) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | 27.2 | 142.0.0.0 | 2026-12-30 |
| MotionMark 1.3.2 | 0.1.0 (7e943c0) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | not recorded | 142.0.0.0 | 2026-12-30 |
| Kraken 1.1 | 0.1.0 (7e943c0) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | 27.2 | 142.0.0.0 | 2026-12-30 |
| ARES-6 | 0.1.0 (7e943c0) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | 27.2 | 142.0.0.0 | 2026-12-30 |
| badssl.com | 0.1.0 (7e943c0) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | not recorded | 142.0.0.0 | 2026-12-30 |
| Web Platform Tests: CSS | 0.1.0 (7e943c0) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | 27.2 | 142.0.0.0 | 2026-12-30 |
| Web Platform Tests: CSP | 0.1.0 (7e943c0) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | 27.2 | 142.0.0.0 | 2026-12-30 |
| Web Platform Tests: IndexedDB | 0.1.0 (7e943c0) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | 27.2 | 142.0.0.0 | 2026-12-30 |

</details>

### Feature events

🥇 has the feature, 🥈 has it partly, blank means not at all. There is no bronze in a feature event.

✅ marks a feature that Swish and at least one other browser have in full. Those 30 are not events and earn no medals: the tick only shows who has them in full.

| Event | <img src="docs/logos/ours.png" width="20" alt=""> Swish | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | <img src="docs/logos/edge.png" width="20" alt=""> Edge | <img src="docs/logos/safari.png" width="20" alt=""> Safari | <img src="docs/logos/opera.png" width="20" alt=""> Opera | Notes |
|---|:---:|:---:|:---:|:---:|:---:|:---:|---|
| **HTML** | | | | | | | |
| HTML parsing with implied tags and error recovery | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | No adoption-agency or foster-parenting yet |
| Character references | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | Swish: every named reference of the HTML standard, and the legacy ones without a semicolon |
| Forms: rendering | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |  |
| Forms: typing and submission | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: text editing with selection, clipboard and undo, lists, checkboxes, validation, keyboard focus, GET and POST; no date, colour or file pickers, no contenteditable |
| XML and XHTML documents | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: strict namespace-aware parser, used for documents in frames; no XSLT or DTD entities |
| Frames (iframe, object) | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: frames of the same origin load, run scripts, are drawn and take clicks; those of other origins are not isolated yet |
| **CSS** | | | | | | | |
| Cascade, specificity, inheritance, !important | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |  |
| Block layout, margin collapsing, floats (Acid1) | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |  |
| Relative, absolute and fixed positioning | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |  |
| Selectors Level 3 | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | Swish: all of it; a site sees as visited only its own pages and what was gone to from them |
| Tables | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |  |
| Generated content (::before, ::after) | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | Swish: text, attributes, counters, quotation marks with the quotes property, pictures, ::marker; no @counter-style |
| Media queries | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | Swish: size, orientation, resolution, pointer and preference features, tested again as the window changes; no print styles |
| Flexbox | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: rows, columns, wrapping, alignment, gaps and flexible sizes; not yet checked against the flexbox test suite |
| Grid | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: named lines and areas, flexible and repeated tracks, dense packing; subgrid for columns only |
| Web fonts (@font-face) | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: TrueType, OpenType, WOFF and WOFF2, variable weights, unicode-range; no font-feature-settings |
| Rounded corners, shadows, gradients | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |  |
| Transforms, transitions, animations | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: transitions, @keyframes, element.animate() and 2D transforms; 3D ones are flattened |
| Custom properties and calc() | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |  |
| CSS Object Model (styleSheets, insertRule, getComputedStyle) | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: rules can be read, inserted and deleted; computed values for the properties the engine supports |
| Multi-column layout |  | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 |  |
| Sticky positioning | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: boxes stick to the top of the window; not to other edges or inside scrolling boxes |
| Filters, blend modes and masks | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: every filter function, backdrop-filter, mix-blend-mode, one mask image or gradient; no SVG filters |
| Print and paged media |  | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 |  |
| **Text** | | | | | | | |
| Latin text layout with system fonts | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |  |
| Complex shaping, bidirectional text, font fallback |  | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 |  |
| **Scripting** | | | | | | | |
| JavaScript JIT compiler |  | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish runs JavaScript in an interpreter, Brio |
| JavaScript | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |  |
| DOM and Web APIs | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: core DOM, events, ranges, timers, fetch, storage, History, observers (mutation, resize, intersection, performance), custom elements; no canvas, workers, IndexedDB or media APIs |
| WebAssembly |  | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 |  |
| Modern ECMAScript (ES2015 and later) | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | By the compat-table tests of ES2015 to ES2025, where Brio, like V8, lacks only proper tail calls |
| Scripts keep running after load (timers, input events) | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |  |
| ES modules and dynamic import | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |  |
| Web Workers and Service Workers | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: dedicated workers with ports, nested workers and modules; no shared or service workers |
| Fetch, XMLHttpRequest and WebSockets | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |  |
| Web Components (custom elements, shadow DOM) | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | Swish: custom elements, templates, shadow DOM with slots and parts, ElementInternals and :state() |
| IndexedDB and Web Storage | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |  |
| **Browser** | | | | | | | |
| Extensions (WebExtensions) | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: content scripts, injected styles, storage and i18n; no background scripts, toolbar buttons or request blocking yet |
| Installs both Chrome (.crx) and Firefox (.xpi) extension packages | 🥈 | 🥈 | 🥈 | 🥈 | 🥈 | 🥈 | Chrome, Edge and Opera take Chrome packages, Firefox takes its own and Safari its own converted form; Swish unpacks both but runs only the parts listed above |
| Address bar, back/forward, reload, link navigation | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |  |
| Tabs | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |  |
| Bookmarks and history | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Session history only |
| Find in page, text selection, copy |  | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 |  |
| Downloads and printing |  | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 |  |
| Developer tools |  | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 |  |
| Accessibility tree and screen-reader support |  | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 |  |
| Process sandboxing and site isolation |  | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 |  |
| Headless screenshots from the command line | ✅ | ✅ | ✅ | ✅ |  | ✅ | Safari has no headless mode |
| Private browsing mode |  | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 |  |
| Password manager and sync across devices |  | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 |  |
| Installable web apps (PWA) |  | 🥇 | 🥈 | 🥇 | 🥇 |  | Firefox: limited on desktop; Opera: not on desktop |
| Tracker blocking on by default |  |  | 🥇 | 🥇 | 🥇 |  | Chrome does not block trackers by default; Opera has a blocker that is off until switched on |
| Reader mode |  | 🥇 | 🥇 | 🥇 | 🥇 | 🥈 | Opera: built in, but may have to be switched on under opera://flags |
| Keyboard shortcuts for tabs and navigation | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |  |
| **Graphics and media** | | | | | | | |
| PNG images | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |  |
| JPEG, GIF, WebP, AVIF images | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: JPEG, WebP and the first frame of a GIF; no AVIF or animation |
| SVG | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: inline and as images, with shapes, gradients, patterns, clipping, masks and text; no filters, markers or text on a path |
| Canvas 2D and WebGL | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: canvas 2D; no WebGL |
| Audio and video playback |  | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 |  |
| GPU-accelerated compositing |  | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | We rasterise on the CPU |
| WebRTC |  | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 |  |
| WebGPU |  | 🥇 | 🥈 | 🥇 | 🥇 | 🥇 | Firefox: shipped on some platforms only |
| Web Audio |  | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 |  |
| Built-in PDF viewer |  | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 |  |
| **Networking** | | | | | | | |
| HTTPS with TLS 1.3 | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |  |
| HTTP/2 and HTTP/3 |  | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 |  |
| Cookies and persistent storage | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |  |
| HTTP cache | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |  |
| Device APIs (WebUSB, Web Serial, Web Bluetooth) |  | 🥇 |  | 🥇 |  | 🥇 | Firefox and Safari do not implement these |
| Proxy and custom certificate settings |  | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 |  |
| **Footprint** | | | | | | | |
| Single self-contained executable | 🥇 |  |  |  |  |  |  |
| No telemetry, accounts or background services | 🥇 |  |  |  |  |  | The others collect telemetry by default |
| Engine written in a memory-safe language | 🥇 | 🥈 | 🥈 | 🥈 |  | 🥈 | The others are mostly C++ with some Rust components |
| Fully open source | ✅ | partly | ✅ | partly | partly | partly | Chromium and WebKit are open; the Chrome, Edge, Opera and Safari products are not |
| Starts in under 100 ms | 🥇 |  |  |  |  |  | Measured in the launch benchmarks above |
| Runs as a single process | 🥇 |  |  |  |  |  | The others start several helper processes |
| Builds from source in minutes with one command | 🥇 |  | 🥈 |  |  |  | cargo build; the others need hours and a large toolchain |
| **Rendering tests** | | | | | | | |
| Acid1 renders correctly | ✅ | ✅ | ✅ | ✅ |  | ✅ | |
| Acid2 renders correctly | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | |

The Swish column is kept in step with the code by hand; the other feature columns are curated and may lag their latest releases. The others are complete browsers with JIT-compiling JavaScript engines, GPU compositors and sandboxes, so they do far more work at start-up than this engine does yet: the speed and memory medals will get harder to keep as features land. Generated by `scripts/podium.py`.

<!-- podium:end -->

<!-- engines:start -->

## Brio among the JavaScript engines

**Brio is at place 8 with a score of 3,308**, among the engines of the [JavaScript engines zoo](https://zoo.js.org/), by the zoo's [own tests](https://github.com/ivankra/javascript-zoo).

| Place | Engine | Written in | JIT | Score | ES1–ES5 | ES6 | ES2016+ |
|---:|---|---|:---:|---:|---:|---:|---:|
| 1 | [V8](https://v8.dev/) | C++ | ✓ | 47,285 | 100% | 98% | 100% |
| 2 | [JavaScriptCore](https://trac.webkit.org/wiki/JavaScriptCore) | C++ | ✓ | 45,366 | 100% | 100% | 100% |
| 3 | [ChakraCore / Chakra Edge](https://github.com/chakra-core/ChakraCore.git) ¹ | C++ | ✓ | 30,263 | 100% | 96% | 50% |
| 4 | [SpiderMonkey](https://spidermonkey.dev/) | C++ | ✓ | 19,782 | 100% | 98% | 100% |
| 5 | [GraalJS](https://www.graalvm.org/javascript/) | Java | ✓ | 11,531 | 100% | 98% | 100% |
| 6 | JScript9 / Chakra | C++ | ✓ | 4,324 | 99% | 11% | 2% |
| 7 | [Nashorn](https://openjdk.org/projects/nashorn/) | Java | ✓ | 3,761 | 99% | 30% | 3% |
| **8** | <img src="docs/logos/brio.png" width="18" alt=""> **Brio** | **Rust** |  | **3,308** | **100%** | **98%** | **100%** |
| 9 | [iv / lv5](https://github.com/Constellation/iv.git) | C++ | ✓ | 3,251 | 98% | 16% | 1% |
| 10 | [Hermes V1](https://hermesengine.dev/) | C++ |  | 2,432 | 98% | 90% | 81% |
| 11 | [QV4 / QJSEngine](https://wiki.qt.io/V4) ¹ | C++ | ✓ | 1,856 | 98% | 87% | 21% |
| 12 | [Hermes](https://hermesengine.dev/) | C++ |  | 1,495 | 99% | 78% | 57% |
| 13 | [Escargot](https://github.com/Samsung/escargot.git) | C++ |  | 1,315 | 100% | 98% | 100% |
| 14 | [QuickJS](https://bellard.org/quickjs/) | C |  | 1,047 | 100% | 97% | 100% |
| 15 | [QuickJS-NG](https://quickjs-ng.github.io/quickjs/) | C |  | 939 | 100% | 97% | 95% |
| 16 | [njs](https://nginx.org/en/docs/njs/index.html) ¹ | C |  | 910 | 88% | 39% | 29% |
| 17 | [LibJS](https://ladybirdbrowser.github.io/libjs-website/) | C++ |  | 731 | 100% | 97% | 100% |
| 18 | [PrimJS](https://github.com/lynx-family/primjs.git) | C++ |  | 711 | 100% | 98% | 68% |
| 19 | [Hako](https://github.com/6over3/hako.git) | C#, Go |  | 676 | 100% | 97% | 95% |
| 20 | [KJS](https://invent.kde.org/frameworks/kjs) ¹ | C++ |  | 653 | 86% | 6% | 4% |
| 21 | [Duktape](https://duktape.org/) | C |  | 637 | 100% | 29% | 8% |
| 22 | [Yantra](https://github.com/yantrajs/yantra.git) ¹ | C# | ✓ | 554 | 78% | 51% | 28% |
| 23 | [castl](https://github.com/PaulBernier/castl.git) ¹ | Lua, JavaScript | ✓ | 511 | 78% | 9% | 5% |
| 24 | [MuJS](https://mujs.com/) ¹ | C |  | 421 | 92% | 1% | 2% |
| 25 | [XS](https://www.moddable.com/faq#what-is-xs) | C |  | 375 | 100% | 98% | 98% |
| 26 | [NiL.JS](https://github.com/nilproject/NiL.JS.git) ¹ | C# |  | 349 | 96% | 44% | 19% |
| 27 | [StarlingMonkey](https://github.com/bytecodealliance/StarlingMonkey.git) ¹ | C++ |  | 321 | 100% | 98% | 94% |
| 28 | [Jurassic](https://github.com/paulbartrum/jurassic.git) ¹ | C# | ✓ | 312 | 98% | 65% | 15% |
| 29 | [SophonJS](https://github.com/gkmail/SophonJS.git) ¹ | C |  | 309 | 84% | 3% | 3% |
| 30 | [fastschema/qjs](https://github.com/fastschema/qjs.git) | Go |  | 292 | 100% | 97% | 93% |
| 31 | [Brimstone](https://github.com/Hans-Halverson/brimstone.git) | Rust |  | 275 | 100% | 97% | 97% |
| 32 | [Sobek](https://github.com/grafana/sobek.git) | Go |  | 275 | 99% | 96% | 66% |
| 33 | [goja](https://github.com/dop251/goja.git) | Go |  | 267 | 99% | 96% | 66% |
| 34 | [JerryScript](https://jerryscript.net/) ¹ | C |  | 242 | 99% | 96% | 70% |
| 35 | [sablejs](https://github.com/sablejs/sablejs.git) | JavaScript |  | 238 | 90% | 3% | 3% |
| 36 | [ModerncQuickJS](https://modernc.org/quickjs) | Go |  | 231 | 100% | 94% | 78% |
| 37 | [Boa](https://boajs.dev/) | Rust |  | 217 | 99% | 98% | 89% |
| 38 | [Kiesel](https://kiesel.dev/) | Zig |  | 214 | 99% | 92% | 94% |
| 39 | [Jint](https://github.com/sebastienros/jint.git) | C# |  | 178 | 99% | 97% | 92% |
| 40 | [eval5](https://github.com/bplok20010/eval5.git) ¹ | TypeScript |  | 118 | 94% | 41% | 31% |
| 41 | [Nova](https://trynova.dev/) ¹ | Rust |  | 100 | 92% | 88% | 84% |
| 42 | [BESEN](https://github.com/BeRo1985/besen.git) ¹ | Pascal | ✓ | 78 | 91% | – | – |
| 43 | [sval](https://github.com/Siubaak/sval.git) | TypeScript |  | 66 | 93% | 86% | 93% |
| 44 | [DMDScript](https://www.digitalmars.com/dscript/) ¹ | D |  | 60 | 74% | 1% | 2% |
| 45 | [otto](https://github.com/robertkrimen/otto.git) ¹ | Go |  | 47 | 91% | 5% | 6% |
| 46 | [rust-js](https://github.com/rust-js/rjs.git) ¹ | Rust |  | 40 | 93% | 2% | 1% |
| 47 | [Yavashark](https://github.com/Sharktheone/yavashark.git) ¹ | Rust |  | 33 | 88% | 64% | 72% |
| 48 | [JS-Interpreter](https://neil.fraser.name/software/JS-Interpreter/docs.html) ¹ | JavaScript |  | 21 | 92% | 3% | 4% |
| 49 | [Js2Py](https://github.com/PiotrDabkowski/Js2Py.git) ¹ | Python |  | 8 | 88% | 7% | 6% |
| 50 | [kodjodevf/js_interpreter](https://github.com/kodjodevf/js_interpreter.git) ¹ | Dart |  | 3 | 80% | 57% | 59% |

The score is that of the V8 benchmark suite, version 7; higher is better, and the fastest engine has 47,285. Those of the others are the zoo's, from its own machine. Brio's is measured by CI and put on the same scale with QuickJS-NG, which runs next to it: Brio got 3,494 there and QuickJS-NG 992, which has 939 in the zoo. Engines with a tick under JIT compile scripts to machine code; the others interpret them. The last columns are the shares of the zoo's conformance tests passed.

¹ Does not get through all eight benchmarks; the score is the mean of those it can do.

<!-- engines:end -->

## Where it stands

This is an early engine. The numbers below are measured anew by CI on every push.

<!-- stands:start -->
| Goal | Today |
|---|---|
| Acid1 | Passes: 98.98% of pixels as in Chrome's picture (Firefox 97.76%, Edge 100.00%, Safari 17.32%, Opera 100.00%); between engines, font anti-aliasing accounts for the last few |
| Acid2 | Passes: 99.95% of pixels as in Chrome's picture (Firefox 99.76%, Edge 100.00%, Safari 98.28%, Opera 100.00%); between engines, font anti-aliasing accounts for the last few |
| Acid3 | 100/100 (Chrome 96, Firefox 96, Edge 96, Safari 96, Opera 96) |
| HTML5test | 321/555 (Chrome 521, Firefox 513, Edge 521, Safari 515, Opera 521) |
| Speed | 8 to 162 ms from launch to pixels on the benchmark pages, against 475 to 3428 ms for the others |
| Memory | 8 to 93 MB, against 146 to 418 MB for the others (memory unique to the process tree) |
| Install size | 8 to 12 MB, against 314 to 1171 MB |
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
| `src/js.rs` | The bridge between scripts and pages: the native DOM primitives that `dom.js` calls |
| `brio/` | Brio, the JavaScript engine: parser, bytecode compiler, interpreter with inline caches, garbage collector, regular expressions, built-in objects; usable on its own (`cargo run -p brio -- file.js`) |
| `src/dom.js` | The DOM API itself (nodes, events, traversal, ranges, timers, style sheets, SVG interfaces), written in JavaScript on those primitives |
| `src/ext.rs` | Extensions: `.crx` / `.xpi` unpacking, manifests, match patterns, the installed set |
| `src/shell.rs` | Window: tabs, toolbar, address bar, scrolling and navigation |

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
