"""The podium as a picture: docs/podium.svg, drawn by podium.py from the medal tally."""
import random
from html import escape

W, H, FLOOR = 1160, 520, 452
BLOCK = 196
# Where each place stands (its left edge), and how high.
STEPS = [(482, 206), (278, 150), (686, 126), (890, 40), (150, 32), (1018, 24)]
# How wide the steps from the fourth place on are.
SMALL = 120
METAL = [("#ffe9a3", "#f5b921", "#a86a05"), ("#ffffff", "#b9c4d3", "#64718a"), ("#ffd3ae", "#d5854a", "#7f431a"), ("#56618a", "#39426a", "#232a4a")]
COLOUR = {"ours": "#338ced", "chrome": "#f47230", "firefox": "#00b894", "edge": "#f2a600", "safari": "#7d5bd0", "opera": "#e0457b"}
STYLE = """
text{font-family:'Segoe UI',system-ui,-apple-system,'Helvetica Neue',Arial,sans-serif;fill:#fff;text-anchor:middle}
.rise{animation:rise .8s cubic-bezier(.2,.9,.3,1.15) backwards}
.show{animation:show .6s ease-out backwards}
.fall{animation:fall 7s linear infinite}
.beam{animation:sway 9s ease-in-out infinite alternate}
.glow{animation:glow 2.8s ease-in-out infinite alternate}
@keyframes rise{from{transform:translateY(260px);opacity:0}}
@keyframes show{from{transform:translateY(-26px);opacity:0}}
@keyframes fall{from{transform:translateY(-120px)}to{transform:translateY(560px)}}
@keyframes sway{from{transform:rotate(-3deg)}to{transform:rotate(3deg)}}
@keyframes glow{from{opacity:.35}to{opacity:.8}}
@media (prefers-reduced-motion:reduce){*{animation:none!important}}
"""


def medal(x, y, r, place, count=None):
    """A medal on its ribbon, with a number on it."""
    light, mid, dark = METAL[place]
    text = "" if count is None else f'<text x="{x}" y="{y + r * .36:.1f}" font-size="{r * 1.05:.1f}" font-weight="800" style="fill:{dark}">{count}</text>'
    return (
        f'<path d="M{x - r * .75:.1f} {y - r * 1.9:.1f}h{r * .7:.1f}L{x + r * .3:.1f} {y - r * .7:.1f}h{-r * .75:.1f}z" fill="#d6365a"/>'
        f'<path d="M{x + r * .75:.1f} {y - r * 1.9:.1f}h{-r * .7:.1f}L{x - r * .3:.1f} {y - r * .7:.1f}h{r * .75:.1f}z" fill="#3b7be0"/>'
        f'<circle cx="{x}" cy="{y}" r="{r}" fill="url(#m{place})" stroke="{dark}" stroke-width="1.5"/>'
        f'<circle cx="{x}" cy="{y}" r="{r * .78:.1f}" fill="none" stroke="{light}" stroke-opacity=".8" stroke-width="1.2"/>{text}'
    )


def draw(standing, names, tally, kinds):
    """The SVG text. standing: browsers, best first; tally: {browser: [gold, silver, bronze]};
    kinds: the kinds of events the medals come from."""
    rnd = random.Random(7)
    out = [
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {H}" width="{W}" height="{H}" role="img">',
        "<title>" + escape("Podium: " + ", ".join(f"{i + 1}. {names[b]} ({tally[b][0]} gold, {tally[b][1]} silver, {tally[b][2]} bronze)" for i, b in enumerate(standing))) + "</title>",
        f"<style>{STYLE}</style><defs>",
        '<linearGradient id="sky" x2="0" y2="1"><stop stop-color="#0d1130"/><stop offset=".62" stop-color="#2b2166"/><stop offset="1" stop-color="#5a2d7c"/></linearGradient>',
        '<linearGradient id="beam" x2="0" y2="1"><stop stop-color="#fff" stop-opacity=".34"/><stop offset="1" stop-color="#fff" stop-opacity="0"/></linearGradient>',
        '<radialGradient id="halo"><stop stop-color="#ffd75e" stop-opacity=".75"/><stop offset="1" stop-color="#ffd75e" stop-opacity="0"/></radialGradient>',
        '<linearGradient id="floor" x2="0" y2="1"><stop stop-color="#171a3d"/><stop offset="1" stop-color="#0a0c22"/></linearGradient>',
        f'<clipPath id="card"><rect width="{W}" height="{H}" rx="22"/></clipPath>',
    ]
    for i, (light, mid, dark) in enumerate(METAL):
        out.append(f'<linearGradient id="f{i}" x2="0" y2="1"><stop stop-color="{mid}"/><stop offset="1" stop-color="{dark}"/></linearGradient>')
        out.append(f'<radialGradient id="m{i}" cx=".35" cy=".3" r=".8"><stop stop-color="{light}"/><stop offset="1" stop-color="{mid}"/></radialGradient>')
    for b in standing:
        out.append(f'<radialGradient id="c-{b}" cx=".35" cy=".28" r=".85"><stop stop-color="#fff" stop-opacity=".55"/><stop offset=".45" stop-color="{COLOUR[b]}" stop-opacity="0"/></radialGradient>')
    out.append(f'</defs><g clip-path="url(#card)"><rect width="{W}" height="{H}" fill="url(#sky)"/>')
    for _ in range(46):
        out.append(f'<circle cx="{rnd.randrange(W)}" cy="{rnd.randrange(250)}" r="{rnd.choice((.7, 1, 1.5))}" fill="#fff" opacity="{rnd.uniform(.25, .8):.2f}"/>')
    for x, lean, late in ((180, 380, 0), (580, 0, -3), (980, -380, -6)):
        out.append(f'<g class="beam" style="transform-origin:{x}px 0;animation-delay:{late}s"><path d="M{x - 16} -12h32L{x + lean + 120} {FLOOR}H{x + lean - 120}z" fill="url(#beam)"/></g>')
    out.append(f'<rect y="{FLOOR}" width="{W}" height="{H - FLOOR}" fill="url(#floor)"/><path d="M0 {FLOOR}H{W}" stroke="#8f7bff" stroke-opacity=".6"/>')
    out.append(f'<ellipse class="glow" cx="{STEPS[0][0] + BLOCK / 2}" cy="{FLOOR - STEPS[0][1] - 70}" rx="150" ry="120" fill="url(#halo)"/>')

    under = STEPS[0][0] + BLOCK / 2
    out.append(f'<text x="{under}" y="{FLOOR + 28}" font-size="15" font-weight="700">All events combined</text>')
    out.append(f'<text x="{under}" y="{FLOOR + 48}" font-size="13" fill-opacity=".7">{escape("  ·  ".join(kinds))}</text>')

    # The outer steps first, so that the winner's stands in front.
    for i in (5, 4, 3, 2, 1, 0):
        if i >= len(standing):
            continue
        b, (x, h) = standing[i], STEPS[i]
        wide = BLOCK if i < 3 else SMALL
        mid, top, wait = x + wide / 2, FLOOR - h, (.6, .3, 0, .9, 1.1, 1.3)[i]
        metal = min(i, 3)
        light = METAL[metal][0]
        out.append(f'<g class="rise" style="animation-delay:{wait}s">')
        out.append(f'<path d="M{x} {top}l16 -14h{wide - 32}l16 14z" fill="{light}"/><rect x="{x}" y="{top}" width="{wide}" height="{h}" fill="url(#f{metal})"/><path d="M{x} {top + .75}h{wide}" stroke="#fff" stroke-opacity=".7" stroke-width="1.5"/>')
        if i < 3:
            out.append(f'<text x="{mid}" y="{top + 72 - 10 * (i == 2)}" font-size="{(68, 60, 50)[i]}" font-weight="900" fill-opacity=".92">{i + 1}</text>')
            for k in range(3):
                out.append(medal(mid - 54 + 54 * k, FLOOR - 24, 15, k, tally[b][k]))
        else:
            out.append(f'<text x="{mid}" y="{top + 22}" font-size="19" font-weight="900">{i + 1}</text>')
            for k in range(3):
                out.append(medal(mid - 36 + 36 * k, FLOOR + 38, 13, k, tally[b][k]))
        out.append("</g>")
        # Whoever stands on it.
        r = (46, 39, 36, 31, 28, 26)[i]
        y = top - r - 18
        mark = "b" if b == "ours" else names[b][0]
        out.append(f'<g class="show" style="animation-delay:{wait + .6:.1f}s"><ellipse cx="{mid}" cy="{top - 7}" rx="{r * .8:.0f}" ry="5" fill="#000" opacity=".3"/>')
        out.append(f'<circle cx="{mid}" cy="{y}" r="{r}" fill="{COLOUR[b]}" stroke="{light}" stroke-width="4"/><circle cx="{mid}" cy="{y}" r="{r - 2}" fill="url(#c-{b})"/>')
        out.append(f'<text x="{mid}" y="{y + r * .36:.1f}" font-size="{r * 1.05:.0f}" font-weight="800">{mark}</text>')
        if i == 0:
            c = y - r - 4
            out.append(f'<path d="M{mid - 30} {c}l-6 -30 18 13 18 -23 18 23 18 -13 -6 30z" fill="url(#m0)" stroke="{METAL[0][2]}" stroke-width="1.5" stroke-linejoin="round"/>')
        out.append(f'<text x="{mid}" y="{y - r - (46 if i == 0 else 14)}" font-size="{(25, 21, 21, 17, 17, 17)[i]}" font-weight="700">{escape(names[b])}</text></g>')

    for _ in range(38):
        x, y, late = rnd.randrange(20, W - 20), rnd.randrange(20, 400), rnd.uniform(-7, 0)
        colour = rnd.choice(("#ffd75e", "#ff6b8b", "#5ad1ff", "#7dffb0", "#c79bff"))
        out.append(f'<g class="fall" style="animation-delay:{late:.1f}s;animation-duration:{rnd.uniform(6, 11):.1f}s"><rect x="{x}" y="{y}" width="{rnd.choice((4, 5, 7))}" height="{rnd.choice((8, 10, 12))}" rx="1" fill="{colour}" opacity=".85" transform="rotate({rnd.randrange(180)} {x} {y})"/></g>')
    out.append("</g></svg>\n")
    return "\n".join(out)
