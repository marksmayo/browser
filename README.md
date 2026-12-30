# <img src="docs/logos/ours.png" width="40" alt=""> Swish

<!-- badges:start -->
[![CI](https://github.com/marksmayo/browser/actions/workflows/ci.yml/badge.svg)](https://github.com/marksmayo/browser/actions/workflows/ci.yml)
[![license: MIT](https://img.shields.io/badge/license-MIT-blue)](LICENSE)
[![platforms: Windows | macOS | Linux](https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux-555)](https://github.com/marksmayo/browser/actions/workflows/ci.yml)
[![engine: Gliss, from scratch](https://img.shields.io/badge/engine-Gliss%2C%20from%20scratch-6a4be0)](ROADMAP.md)
[![JavaScript: Brio, in the making](https://img.shields.io/badge/JavaScript-Brio%2C%20in%20the%20making-f2664f)](ROADMAP.md)
[![Last commit](https://img.shields.io/github/last-commit/marksmayo/browser)](https://github.com/marksmayo/browser/commits/main)

[![Acid1: pass](https://img.shields.io/badge/Acid1-pass-brightgreen)](#podium)
[![Acid2: pass](https://img.shields.io/badge/Acid2-pass-brightgreen)](#podium)
[![Acid3: 100/100](https://img.shields.io/badge/Acid3-100%2F100-brightgreen)](#podium)
[![HTML5test: 280/555](https://img.shields.io/badge/HTML5test-280%2F555-yellow)](#podium)
[![CSS3 Test: 35% (best: 73%)](https://img.shields.io/badge/CSS3%20Test-35%25%20%28best%3A%2073%25%29-yellow)](#podium)
[![WPT DOM: 2,957 (best: 13,763)](https://img.shields.io/badge/WPT%20DOM-2%2C957%20%28best%3A%2013%2C763%29-orange)](#podium)
[![WPT CSS: 85 (best: 420)](https://img.shields.io/badge/WPT%20CSS-85%20%28best%3A%20420%29-orange)](#podium)
[![WPT WebRTC: does not finish yet](https://img.shields.io/badge/WPT%20WebRTC-does%20not%20finish%20yet-lightgrey)](#podium)
[![WPT CSP: 5 (best: 15)](https://img.shields.io/badge/WPT%20CSP-5%20%28best%3A%2015%29-orange)](#podium)
[![BrowserAudit: 248 (best: 398)](https://img.shields.io/badge/BrowserAudit-248%20%28best%3A%20398%29-yellow)](#podium)
[![badssl.com: does not finish yet](https://img.shields.io/badge/badssl.com-does%20not%20finish%20yet-lightgrey)](#podium)
[![Speedometer 3.1: does not finish yet](https://img.shields.io/badge/Speedometer%203.1-does%20not%20finish%20yet-lightgrey)](#podium)
[![JetStream 3: does not finish yet](https://img.shields.io/badge/JetStream%203-does%20not%20finish%20yet-lightgrey)](#podium)
[![MotionMark 1.3.2: does not finish yet](https://img.shields.io/badge/MotionMark%201.3.2-does%20not%20finish%20yet-lightgrey)](#podium)
[![Octane 2.0: does not finish yet](https://img.shields.io/badge/Octane%202.0-does%20not%20finish%20yet-lightgrey)](#podium)
[![Kraken 1.1: does not finish yet](https://img.shields.io/badge/Kraken%201.1-does%20not%20finish%20yet-lightgrey)](#podium)
[![ARES-6: does not finish yet](https://img.shields.io/badge/ARES--6-does%20not%20finish%20yet-lightgrey)](#podium)
[![coverage: 56%](https://img.shields.io/badge/coverage-56%25-yellow)](#results)
[![install size: 13.5 MB](https://img.shields.io/badge/install%20size-13.5%20MB-informational)](#podium)

[![lines of code: 44,578](https://img.shields.io/badge/lines%20of%20code-44%2C578-informational)](https://github.com/marksmayo/browser)
[![Rust: 37,791](https://img.shields.io/badge/Rust-37%2C791-dea584?logo=rust&logoColor=white)](https://github.com/marksmayo/browser/search?l=Rust)
[![JavaScript: 4,892](https://img.shields.io/badge/JavaScript-4%2C892-f1e05a?logo=javascript&logoColor=white)](https://github.com/marksmayo/browser/search?l=JavaScript)
[![Python: 1,605](https://img.shields.io/badge/Python-1%2C605-3572a5?logo=python&logoColor=white)](https://github.com/marksmayo/browser/search?l=Python)
[![YAML: 287](https://img.shields.io/badge/YAML-287-cb171e?logo=yaml&logoColor=white)](https://github.com/marksmayo/browser/search?l=YAML)
[![CSS: 3](https://img.shields.io/badge/CSS-3-663399?logo=css&logoColor=white)](https://github.com/marksmayo/browser/search?l=CSS)
<!-- badges:end -->

Swish is a cross-platform web browser on **Gliss**, its own engine, written from scratch in Rust and built to be fast.
Its JavaScript engine, **Brio**, is being written; until it is ready, scripts run in Boa.

Nothing is borrowed from an existing engine: the HTML parser, CSS parser, selector matching, cascade,
layout (blocks, floats, inline text, tables, positioning) and the software rasteriser all live in this
repository. It runs on Windows, macOS and Linux as a single small executable.

<p align="center"><img src="docs/brand.jpg" width="760" alt="Swish, the browser; Gliss, the rendering and layout engine; Brio, the JavaScript engine"></p>

<!-- podium:start -->

## Podium

<p align="center"><img alt="1. Chrome, 60 gold; 2. Firefox, 51 gold; 3. Edge, 51 gold; 4. Safari, 50 gold; 5. Opera, 49 gold; 6. Swish, 39 gold" src="docs/podium.svg" width="860"></p>

| Place | Browser | 🥇 Gold | 🥈 Silver | 🥉 Bronze | Total |
|---:|---|---:|---:|---:|---:|
| 1 | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | 60 | 35 | 4 | 99 |
| 2 | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | 51 | 12 | 34 | 97 |
| 3 | <img src="docs/logos/edge.png" width="20" alt=""> Edge | 51 | 12 | 5 | 68 |
| 4 | <img src="docs/logos/safari.png" width="20" alt=""> Safari | 50 | 2 | 0 | 52 |
| 5 | <img src="docs/logos/opera.png" width="20" alt=""> Opera | 49 | 5 | 1 | 55 |
| 6 | <img src="docs/logos/ours.png" width="20" alt=""> Swish | 39 | 27 | 2 | 68 |

Placings count the medals of every event on this page, ordered by golds, then silvers, then bronzes. Where they come from (🥇 / 🥈 / 🥉):

| Events | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | <img src="docs/logos/edge.png" width="20" alt=""> Edge | <img src="docs/logos/safari.png" width="20" alt=""> Safari | <img src="docs/logos/opera.png" width="20" alt=""> Opera | <img src="docs/logos/ours.png" width="20" alt=""> Swish |
|---|:---:|:---:|:---:|:---:|:---:|:---:|
| Speed | 0 / 14 / 0 | 0 / 0 / 13 | 0 / 0 / 1 | 0 / 0 / 0 | 0 / 0 / 0 | 14 / 0 / 0 |
| Memory | 0 / 13 / 1 | 0 / 1 / 13 | 0 / 0 / 0 | 0 / 0 / 0 | 0 / 0 / 0 | 14 / 0 / 0 |
| Footprint | 0 / 2 / 1 | 0 / 2 / 1 | 0 / 0 / 1 | 0 / 0 / 0 | 0 / 0 / 1 | 4 / 0 / 0 |
| Popular sites | 1 / 0 / 2 | 2 / 1 / 0 | 0 / 0 / 3 | 0 / 0 / 0 | 0 / 0 / 0 | 0 / 2 / 0 |
| Conformance | 11 / 4 / 0 | 3 / 3 / 7 | 2 / 10 / 0 | 2 / 1 / 0 | 3 / 2 / 0 | 1 / 0 / 2 |
| Features | 48 / 2 / 0 | 46 / 5 / 0 | 49 / 2 / 0 | 48 / 1 / 0 | 46 / 3 / 0 | 6 / 25 / 0 |
| **All events** | **60 / 35 / 4** | **51 / 12 / 34** | **51 / 12 / 5** | **50 / 2 / 0** | **49 / 5 / 1** | **39 / 27 / 2** |

### Measured events

Ranked on results from the CI run (Linux, Windows, macOS; averaged where an event ran on more than one system). Lower is better for time, memory and size; higher is better for scores. Popular sites and conformance run on Linux, but Safari only exists on a Mac, and it and Opera are run there: † marks a result that depends on the speed of that other machine, which is shown but earns no medal. Safari and Opera cannot be told to load a page and write a picture of it from the command line, which is how speed and memory are measured; Safari's engine is part of macOS, so its size cannot be told apart.

| Event | <img src="docs/logos/ours.png" width="20" alt=""> Swish | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | <img src="docs/logos/edge.png" width="20" alt=""> Edge | <img src="docs/logos/safari.png" width="20" alt=""> Safari | <img src="docs/logos/opera.png" width="20" alt=""> Opera |
|---|---:|---:|---:|---:|---:|---:|
| **Speed** | | | | | | |
| Launch to pixels: blank page | 🥇 21 ms | 🥈 1133 ms | 🥉 1567 ms | 1742 ms | not measured | not measured |
| Launch to pixels: long article | 🥇 36 ms | 🥈 1193 ms | 🥉 1579 ms | 1740 ms | not measured | not measured |
| Launch to pixels: 1,500-row table | 🥇 76 ms | 🥈 1240 ms | 🥉 1513 ms | 1898 ms | not measured | not measured |
| Launch to pixels: 600 floats | 🥇 30 ms | 🥈 1186 ms | 1734 ms | 🥉 1709 ms | not measured | not measured |
| Launch to pixels: deeply nested boxes | 🥇 24 ms | 🥈 1084 ms | 🥉 1300 ms | 1807 ms | not measured | not measured |
| Launch to pixels: 55,000-node document | 🥇 123 ms | 🥈 1316 ms | 🥉 1444 ms | 2207 ms | not measured | not measured |
| Launch to pixels: 3,000 rows built by JavaScript | 🥇 598 ms | 🥈 1219 ms | 🥉 1542 ms | 1792 ms | not measured | not measured |
| Launch to pixels: 1,500 style rules on 4,000 elements | 🥇 126 ms | 🥈 1214 ms | 🥉 1299 ms | 1893 ms | not measured | not measured |
| Launch to pixels: 1,500 overlapping positioned boxes | 🥇 28 ms | 🥈 1136 ms | 🥉 1297 ms | 1717 ms | not measured | not measured |
| Launch to pixels: 18,000 inline spans and links | 🥇 106 ms | 🥈 1306 ms | 🥉 1349 ms | 2081 ms | not measured | not measured |
| Launch to pixels: 200 PNG images | 🥇 44 ms | 🥈 1152 ms | 🥉 1225 ms | 1714 ms | not measured | not measured |
| Launch to pixels: 1,200 form controls | 🥇 28 ms | 🥈 1104 ms | 🥉 1505 ms | 1921 ms | not measured | not measured |
| Launch to pixels: JavaScript computation (sieve, sort, strings, JSON) | 🥇 778 ms | 🥈 1121 ms | 🥉 1501 ms | 1706 ms | not measured | not measured |
| Launch to pixels: DOM queries and updates from JavaScript | 🥇 457 ms | 🥈 1095 ms | 🥉 1240 ms | 1725 ms | not measured | not measured |
| **Memory** | | | | | | |
| Peak memory: blank page | 🥇 6 MB | 🥈 166 MB | 🥉 211 MB | 239 MB | not measured | not measured |
| Peak memory: long article | 🥇 22 MB | 🥈 186 MB | 🥉 217 MB | 260 MB | not measured | not measured |
| Peak memory: 1,500-row table | 🥇 39 MB | 🥉 280 MB | 🥈 228 MB | 372 MB | not measured | not measured |
| Peak memory: 600 floats | 🥇 18 MB | 🥈 177 MB | 🥉 215 MB | 251 MB | not measured | not measured |
| Peak memory: deeply nested boxes | 🥇 18 MB | 🥈 181 MB | 🥉 230 MB | 254 MB | not measured | not measured |
| Peak memory: 55,000-node document | 🥇 85 MB | 🥈 248 MB | 🥉 264 MB | 315 MB | not measured | not measured |
| Peak memory: 3,000 rows built by JavaScript | 🥇 63 MB | 🥈 211 MB | 🥉 227 MB | 293 MB | not measured | not measured |
| Peak memory: 1,500 style rules on 4,000 elements | 🥇 46 MB | 🥈 214 MB | 🥉 233 MB | 291 MB | not measured | not measured |
| Peak memory: 1,500 overlapping positioned boxes | 🥇 14 MB | 🥈 185 MB | 🥉 231 MB | 254 MB | not measured | not measured |
| Peak memory: 18,000 inline spans and links | 🥇 69 MB | 🥈 227 MB | 🥉 242 MB | 299 MB | not measured | not measured |
| Peak memory: 200 PNG images | 🥇 16 MB | 🥈 179 MB | 🥉 230 MB | 251 MB | not measured | not measured |
| Peak memory: 1,200 form controls | 🥇 20 MB | 🥈 189 MB | 🥉 228 MB | 261 MB | not measured | not measured |
| Peak memory: JavaScript computation (sieve, sort, strings, JSON) | 🥇 39 MB | 🥈 176 MB | 🥉 211 MB | 247 MB | not measured | not measured |
| Peak memory: DOM queries and updates from JavaScript | 🥇 45 MB | 🥈 189 MB | 🥉 225 MB | 268 MB | not measured | not measured |
| **Footprint** | | | | | | |
| Install size | 🥇 13.5 MB | 578.8 MB | 🥈 401.7 MB | 938.0 MB | not measured | 🥉 423.6 MB |
| Processes started to show one page | 🥇 1 | 🥉 12 | 🥈 6 | 15 | not measured | not measured |
| CPU time to show the 55,000-node document | 🥇 115 ms | 🥈 1749 ms | 🥉 2465 ms | 2842 ms | not measured | not measured |
| Disk written by a first run (new profile) | 🥇 0.0 MB | 🥈 2.9 MB | 14.8 MB | 🥉 5.6 MB | not measured | not measured |
| **Popular sites** | | | | | | |
| Sites loaded without an error (of the 100 most popular) | 🥈 79 | 🥉 70 | 🥇 86 | 🥉 70 | no result | no result |
| Most sites in a row without an error | 🥈 22 | 🥉 13 | 🥇 30 | 🥉 13 | no result | no result |
| Median time to load a site (67 that all of them loaded) | 2.9 s | 🥇 1.3 s | 🥈 1.3 s | 🥉 1.4 s | no result | no result |
| **Conformance** | | | | | | |
| Acid3 score (out of 100) | 🥇 100 | 🥈 96 | 🥈 96 | 🥈 96 | 🥈 96 | 🥈 96 |
| HTML5test score (out of 555) | 280 | 🥈 521 | 513 | 🥈 521 | 515 | 🥇 523 |
| CSS3 Test (percent of CSS features recognised) | 35% | 🥇 73% | 68% | 🥇 73% | 68% | 🥇 73% |
| Web Platform Tests: DOM subset (subtests passed) | 2957 | 🥇 13763 | 🥇 13763 | no result | 🥇 13763 | 🥇 13763 |
| Web Platform Tests: WebRTC subset (subtests passed) | no result | 🥈 220 | 🥇 265 | 🥈 220 | 192 | 204 |
| BrowserAudit (security tests passed) | 248 | 🥈 398 | 🥈 398 | 🥈 398 | 🥇 402 | 🥈 398 |
| Octane 2.0 JavaScript score | no result | 🥇 76697 | 🥉 52218 | 🥈 74152 | 49326† | 66984† |
| Speedometer 3.1 (runs per minute) | no result | 🥇 23.0 | 🥉 14.7 | 🥈 16.9 | 11.6† | 24.0† |
| JetStream 3 (JavaScript and WebAssembly) | no result | 🥇 157.2 | 🥉 107.8 | 🥈 144.3 | 134.1† | 223.1† |
| MotionMark 1.3.2 (animation) | no result | 🥇 967.8 | 🥉 611.4 | 🥈 900.0 | no result | 576.2† |
| Kraken 1.1 (Mozilla's JavaScript suite) | no result | 🥇 335 ms | 🥉 425 ms | 🥈 346 ms | no result | no result |
| ARES-6 (newer JavaScript) | no result | 🥇 7.5 ms | 🥉 12.2 ms | 🥈 7.7 ms | no result | no result |
| badssl.com (servers with good and bad security, treated as they should be) | no result | 🥇 36 | 🥉 29 | 🥇 36 | no result | no result |
| Web Platform Tests: CSS subset (subtests passed) | 🥉 85 | 🥇 420 | 🥈 414 | no result | no result | no result |
| Web Platform Tests: Content Security Policy subset (subtests passed) | 🥉 5 | 🥇 15 | 🥇 15 | no result | no result | no result |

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
| Speed, memory and footprint (macOS) | 0.1.0 (2aea938) | 159.0.8154.59 | 162.0 | 159.0.4402.55 | not recorded | not recorded | 2026-12-30 |
| Speed, memory and footprint (Linux) | 0.1.0 (7afcd26) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | not recorded | 143.0.6115.8 | 2026-12-30 |
| Speed, memory and footprint (Windows) | 0.1.0 (7afcd26) | 159.0.8154.59 | 162.0 | 159.0.4402.55 | not recorded | 142.0.6098.63 | 2026-12-30 |
| Popular sites | 0.1.0 (7afcd26) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | not recorded | not recorded | 2026-12-30 |
| Acid1 | 0.1.0 (7afcd26) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | 27.2 | 142.0.0.0 | 2026-12-30 |
| Acid2 | 0.1.0 (7afcd26) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | 27.2 | 142.0.0.0 | 2026-12-30 |
| Acid3 | 0.1.0 (7afcd26) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | 27.2 | 142.0.0.0 | 2026-12-30 |
| HTML5test | 0.1.0 (7afcd26) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | 27.2 | 142.0.0.0 | 2026-12-30 |
| CSS3 Test | 0.1.0 (7afcd26) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | 27.2 | 142.0.0.0 | 2026-12-30 |
| Octane 2.0 | 0.1.0 (7afcd26) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | 27.2 | 142.0.0.0 | 2026-12-30 |
| Speedometer 3.1 | 0.1.0 (7afcd26) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | 27.2 | 142.0.0.0 | 2026-12-30 |
| Web Platform Tests: WebRTC | 0.1.0 (7afcd26) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | 27.2 | 142.0.0.0 | 2026-12-30 |
| Web Platform Tests: DOM | 0.1.0 (7afcd26) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | 27.2 | 142.0.0.0 | 2026-12-30 |
| BrowserAudit | 0.1.0 (7afcd26) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | 27.2 | 142.0.0.0 | 2026-12-30 |
| JetStream 3 | 0.1.0 (7afcd26) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | 27.2 | 142.0.0.0 | 2026-12-30 |
| MotionMark 1.3.2 | 0.1.0 (7afcd26) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | not recorded | 142.0.0.0 | 2026-12-30 |
| Kraken 1.1 | 0.1.0 (7afcd26) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | not recorded | not recorded | 2026-12-30 |
| ARES-6 | 0.1.0 (7afcd26) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | not recorded | not recorded | 2026-12-30 |
| badssl.com | 0.1.0 (7afcd26) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | not recorded | not recorded | 2026-12-30 |
| Web Platform Tests: CSS | 0.1.0 (7afcd26) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | not recorded | not recorded | 2026-12-30 |
| Web Platform Tests: CSP | 0.1.0 (7afcd26) | 159.0.8154.58 | 162.0 | 159.0.4402.55 | not recorded | not recorded | 2026-12-30 |

</details>

### Feature events

🥇 has the feature, 🥈 has it partly, blank means not at all. There is no bronze in a feature event.

✅ marks a feature that Swish and at least one other browser have in full. Those 23 are not events and earn no medals: the tick only shows who has them in full.

| Event | <img src="docs/logos/ours.png" width="20" alt=""> Swish | <img src="docs/logos/chrome.png" width="20" alt=""> Chrome | <img src="docs/logos/firefox.png" width="20" alt=""> Firefox | <img src="docs/logos/edge.png" width="20" alt=""> Edge | <img src="docs/logos/safari.png" width="20" alt=""> Safari | <img src="docs/logos/opera.png" width="20" alt=""> Opera | Notes |
|---|:---:|:---:|:---:|:---:|:---:|:---:|---|
| **HTML** | | | | | | | |
| HTML parsing with implied tags and error recovery | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | No adoption-agency or foster-parenting yet |
| Character references | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Common named entities only |
| Forms: rendering | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |  |
| Forms: typing and submission | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: text editing with selection, clipboard and undo, lists, checkboxes, validation, keyboard focus, GET and POST; no date, colour or file pickers, no contenteditable |
| XML and XHTML documents | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: strict namespace-aware parser, used for documents in frames; no XSLT or DTD entities |
| Frames (iframe, object) | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: frames of the same origin load, run scripts, are drawn and take clicks; those of other origins are not isolated yet |
| **CSS** | | | | | | | |
| Cascade, specificity, inheritance, !important | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |  |
| Block layout, margin collapsing, floats (Acid1) | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |  |
| Relative, absolute and fixed positioning | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |  |
| Selectors Level 3 | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: all of it but :visited, ::first-line and ::first-letter |
| Tables | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |  |
| Generated content (::before, ::after) | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | No counters |
| Media queries | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Width, height, orientation and colour features, tested when the page loads; not re-tested on resize |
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
| JavaScript JIT compiler |  | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish runs JavaScript in the Boa interpreter |
| JavaScript | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |  |
| DOM and Web APIs | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: core DOM, events, ranges, timers, fetch, storage, History, observers (mutation, resize, intersection, performance), custom elements; no canvas, workers, IndexedDB or media APIs |
| WebAssembly |  | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 |  |
| Modern ECMAScript (ES2015 and later) | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: the Boa interpreter passes most, not all, of the test262 suite |
| Scripts keep running after load (timers, input events) | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |  |
| ES modules and dynamic import | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |  |
| Web Workers and Service Workers |  | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 |  |
| Fetch, XMLHttpRequest and WebSockets | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |  |
| Web Components (custom elements, shadow DOM) | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: custom elements, templates and shadow DOM; no ElementInternals |
| IndexedDB and Web Storage | 🥈 | 🥇 | 🥇 | 🥇 | 🥇 | 🥇 | Swish: localStorage and sessionStorage; no IndexedDB |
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
<!-- engines:end -->

## Where it stands

This is an early engine. The numbers below are measured anew by CI on every push.

<!-- stands:start -->
| Goal | Today |
|---|---|
| Acid1 | Passes: 98.98% of pixels as in Chrome's picture (Firefox 97.76%, Edge 100.00%, Safari 17.32%, Opera 100.00%); between engines, font anti-aliasing accounts for the last few |
| Acid2 | Passes: 99.95% of pixels as in Chrome's picture (Firefox 99.76%, Edge 100.00%, Safari 98.28%, Opera 100.00%); between engines, font anti-aliasing accounts for the last few |
| Acid3 | 100/100 (Chrome 96, Firefox 96, Edge 96, Safari 96, Opera 96) |
| HTML5test | 280/555 (Chrome 521, Firefox 513, Edge 521, Safari 515, Opera 523) |
| Speed | 10 to 950 ms from launch to pixels on the benchmark pages, against 490 to 3156 ms for the others |
| Memory | 4 to 91 MB, against 142 to 421 MB for the others (memory unique to the process tree) |
| Install size | 11 to 16 MB, against 314 to 1171 MB |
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
