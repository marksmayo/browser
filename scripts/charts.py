#!/usr/bin/env python3
"""Draw results/sites.json (written by bench/sites.py) as SVG charts in docs/, light and dark."""
import json
import math
from html import escape
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
NAME = {"ours": "browser (ours)", "chrome": "Chrome", "firefox": "Firefox", "edge": "Edge", "safari": "Safari", "opera": "Opera"}
THEMES = {
    "light": {"surface": "#ffffff", "text": "#191919", "soft": "#666666", "grid": "#e6e6e6", "ours": "#257de0", "chrome": "#f47230", "firefox": "#00b894", "edge": "#f2a600", "safari": "#6f42c1", "opera": "#e0457b"},
    "dark": {"surface": "#191919", "text": "#efefef", "soft": "#9c9c9c", "grid": "#333333", "ours": "#338ced", "chrome": "#e76624", "firefox": "#00a888", "edge": "#d28e05", "safari": "#7d5bd0", "opera": "#cf3f74"},
}
W, H = 860, 440
LEFT, RIGHT, TOP, BOTTOM = 56, 176, 104, 52


def ticks(most, about=5):
    """Round steps from zero that reach the largest value."""
    raw = most / about
    power = 10 ** math.floor(math.log10(raw)) if raw > 0 else 1
    step = next(s * power for s in (1, 2, 5, 10) if s * power >= raw)
    out = [0]
    while out[-1] < most - 1e-9:
        out.append(round(out[-1] + step, 6))
    return out


def chart(theme, title, subtitle, series, xs, ys, xlabel, crosses, note):
    """series: {browser: (points, end label)}. crosses: {browser: points}."""
    c = THEMES[theme]
    pw, ph = W - LEFT - RIGHT, H - TOP - BOTTOM
    x = lambda v: LEFT + pw * v / xs[-1]
    y = lambda v: TOP + ph * (1 - v / ys[-1])
    text = lambda px, py, s, size=12, fill="soft", more="": f'<text x="{px:.1f}" y="{py:.1f}" font-size="{size}" fill="{c[fill]}" {more}>{escape(s)}</text>'
    o = [
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {H}" width="{W}" height="{H}" role="img" font-family="system-ui, -apple-system, Segoe UI, Helvetica, Arial, sans-serif">',
        f"<title>{escape(title)}</title><desc>{escape('; '.join(f'{NAME[b]}: {label}' for b, (_, label) in series.items()))}</desc>",
        f'<rect width="{W}" height="{H}" fill="{c["surface"]}"/>',
        text(16, 28, title, 17, "text", 'font-weight="600"'),
        text(16, 48, subtitle, 12.5),
    ]
    at = 16
    for b in series:
        o.append(f'<line x1="{at}" y1="74" x2="{at + 18}" y2="74" stroke="{c[b]}" stroke-width="2" stroke-linecap="round"/>')
        o.append(text(at + 24, 78, NAME[b], 12, "text"))
        at += 24 + 7 * len(NAME[b]) + 22
    if crosses:
        o.append(f'<path d="M{at} 70l8 8m0 -8l-8 8" stroke="{c["text"]}" stroke-width="1.5"/>')
        o.append(text(at + 14, 78, note))
    for v in ys:
        o.append(f'<line x1="{LEFT}" y1="{y(v):.1f}" x2="{LEFT + pw}" y2="{y(v):.1f}" stroke="{c["grid"]}"/>')
        o.append(text(LEFT - 8, y(v) + 4, f"{v:g}", 12, "soft", 'text-anchor="end"'))
    for v in xs:
        o.append(text(x(v), TOP + ph + 20, f"{v:g}", 12, "soft", 'text-anchor="middle"'))
    o.append(text(LEFT + pw / 2, H - 10, xlabel, 12, "soft", 'text-anchor="middle"'))
    for b, (points, _) in reversed(series.items()):
        path = "M" + "L".join(f"{x(px):.1f} {y(py):.1f}" for px, py in points)
        o.append(f'<path d="{path}" fill="none" stroke="{c[b]}" stroke-width="2" stroke-linejoin="round" stroke-linecap="round"/>')
    for b, points in crosses.items():
        for px, py in points:
            o.append(f'<path d="M{x(px) - 3.5:.1f} {y(py) - 3.5:.1f}l7 7m0 -7l-7 7" stroke="{c["surface"]}" stroke-width="4"/>')
            o.append(f'<path d="M{x(px) - 3.5:.1f} {y(py) - 3.5:.1f}l7 7m0 -7l-7 7" stroke="{c["text"]}" stroke-width="1.5"/>')
    # Names at the ends of the lines, moved apart where they would touch, with a thin line back.
    ends = sorted(((y(points[-1][1]), x(points[-1][0]), b, label) for b, (points, label) in series.items()))
    spots = []
    for e in ends:
        spots.append(max(e[0], spots[-1] + 32) if spots else e[0])
    over = max(0, spots[-1] - (TOP + ph)) if spots else 0
    for i in range(len(spots) - 1, -1, -1):
        spots[i] = min(spots[i] - (over if i == len(spots) - 1 else 0), spots[i + 1] - 32 if i + 1 < len(spots) else 1e9)
    for (ey, ex, b, label), sy in zip(ends, spots):
        o.append(f'<circle cx="{ex:.1f}" cy="{ey:.1f}" r="6" fill="{c["surface"]}"/><circle cx="{ex:.1f}" cy="{ey:.1f}" r="4" fill="{c[b]}"/>')
        if abs(sy - ey) > 3:
            o.append(f'<path d="M{ex + 7:.1f} {ey:.1f}L{LEFT + pw + 14} {sy:.1f}" stroke="{c["soft"]}" stroke-width="1" fill="none"/>')
        o.append(text(LEFT + pw + 18, sy - 1, NAME[b], 12, "text", 'font-weight="600"'))
        o.append(text(LEFT + pw + 18, sy + 13, label, 11.5))
    o.append("</svg>")
    return "\n".join(o) + "\n"


def main():
    path = ROOT / "results" / "sites.json"
    if not path.is_file():
        print("charts: no results/sites.json yet")
        return
    data = json.loads(path.read_text(encoding="utf-8"))
    n = len(data["sites"])
    tours = {b: data["browsers"][b] for b in NAME if b in data["browsers"]}
    where = f"{data['os'].replace('Darwin', 'macOS')}, {data['date']}"

    row, crosses, most = {}, {}, 0
    for b, tour in tours.items():
        total, points, failed = 0, [(0, 0)], []
        for i, r in enumerate(tour, 1):
            total += r["ms"] / 60000
            points.append((i, total))
            if r["error"]:
                failed.append((i, total))
        most = max(most, total)
        row[b] = (points, f"{total:.1f} min, {len(failed)} failed")
        crosses[b] = failed
    within = {}
    for b, tour in tours.items():
        good = sorted(r["ms"] / 1000 for r in tour if not r["error"])
        points = [(0, 0)]
        for i, s in enumerate(good, 1):
            if s > 20:
                break
            points += [(s, i - 1), (s, i)]
        points.append((20, points[-1][1]))
        middle = good[len(good) // 2] if good else 0
        within[b] = (points, f"{len(good)} of {n}, median {middle:.1f} s")
    docs = ROOT / "docs"
    docs.mkdir(exist_ok=True)
    xs = ticks(n)
    for theme in THEMES:
        (docs / f"sites-row-{theme}.svg").write_text(chart(
            theme, f"The {n} most popular sites, one after another", f"Minutes gone by after each site, in one session per browser ({where})", row, xs, ticks(most), "Sites visited, most popular first", crosses,
            "a site that did not load"), encoding="utf-8", newline="\n")
        (docs / f"sites-within-{theme}.svg").write_text(chart(
            theme, "How many of them have loaded within so many seconds", f"Sites loaded without an error; higher and further left is better ({where})", within, [0, 5, 10, 15, 20], ticks(n), "Seconds from asking for the site to its load event",
            {}, ""), encoding="utf-8", newline="\n")
    print("charts:", ", ".join(f"{NAME[b]} {label}" for b, (_, label) in within.items()))


if __name__ == "__main__":
    main()
