#!/usr/bin/env python3
"""Generate the benchmark page corpus (deterministic, no network).

Every page sticks to features that all four browsers support and render the
same way (no flexbox or grid), so the comparison is like for like. Three pages
(script, compute, query) do their work in JavaScript.
"""
import random
import sys
from pathlib import Path

WORDS = (
    "lorem ipsum dolor sit amet consectetur adipiscing elit sed do eiusmod tempor incididunt ut labore et "
    "dolore magna aliqua enim ad minim veniam quis nostrud exercitation ullamco laboris nisi aliquip ex ea "
    "commodo consequat duis aute irure in reprehenderit voluptate velit esse cillum fugiat nulla pariatur"
).split()


def words(rng, n):
    return " ".join(rng.choice(WORDS) for _ in range(n))


def page(title, css, body):
    return f"<!DOCTYPE html>\n<html><head><meta charset=utf-8><title>{title}</title>\n<style>{css}</style></head>\n<body>\n{body}\n</body></html>\n"


def blank(rng):
    return page("Blank", "", "")


def article(rng):
    css = "body{font-family:serif;margin:40px auto;width:700px;line-height:1.5}h2{border-bottom:1px solid #ccc}a{color:#06c}blockquote{border-left:4px solid #ddd;margin-left:0;padding-left:16px;color:#555}"
    parts = ["<h1>A long article</h1>"]
    for s in range(40):
        parts.append(f"<h2>Section {s + 1}: {words(rng, 4)}</h2>")
        for _ in range(5):
            text = words(rng, 90).split()
            for i in range(8, len(text), 17):
                text[i] = f'<a href="#s{i}">{text[i]}</a>'
            for i in range(5, len(text), 23):
                text[i] = f"<b>{text[i]}</b>"
            for i in range(11, len(text), 29):
                text[i] = f"<em>{text[i]}</em>"
            parts.append("<p>" + " ".join(text) + "</p>")
        parts.append("<blockquote>" + words(rng, 40) + "</blockquote>")
        parts.append("<ul>" + "".join(f"<li>{words(rng, 9)}</li>" for _ in range(5)) + "</ul>")
    return page("Article", css, "\n".join(parts))


def table(rng):
    css = "body{font-family:sans-serif;font-size:13px}table{border-spacing:0}td,th{border:1px solid #bbb;padding:3px 8px}th{background:#eee}tr.alt td{background:#f7f7fa}"
    rows = ["<tr>" + "".join(f"<th>Column {c}</th>" for c in range(6)) + "</tr>"]
    for r in range(1500):
        cls = ' class="alt"' if r % 2 else ""
        rows.append(f"<tr{cls}><td>{r}</td>" + "".join(f"<td>{words(rng, rng.randint(1, 4))}</td>" for _ in range(5)) + "</tr>")
    return page("Table", css, "<table>\n" + "\n".join(rows) + "\n</table>")


def floats(rng):
    css = (
        "body{font-family:sans-serif;margin:10px}.card{float:left;width:150px;height:110px;margin:6px;padding:8px;"
        "border:2px solid #345;background:#e8eef7;font-size:12px}.card h3{margin:0 0 4px;font-size:14px;color:#123}"
        ".wide{width:330px}.r{float:right;background:#fde8e8;border-color:#a33}.clear{clear:both}"
    )
    cards = []
    for i in range(600):
        cls = "card" + (" wide" if i % 7 == 0 else "") + (" r" if i % 11 == 0 else "")
        cards.append(f'<div class="{cls}"><h3>Card {i}</h3>{words(rng, 10)}</div>')
        if i % 50 == 49:
            cards.append('<div class="clear"></div><p>' + words(rng, 30) + "</p>")
    return page("Floats", css, "\n".join(cards))


def nested(rng):
    css = "body{font-family:sans-serif;font-size:12px}div{border:1px solid #89a;padding:1px;margin:1px}.leaf{background:#f0f4ff;border-color:#ccd}"
    depth = 120
    body = "<div>" * depth + words(rng, 20) + "</div>" * depth
    blocks = []
    for i in range(400):
        blocks.append("<div><div><div><div class=leaf>" + words(rng, 6) + "</div><div class=leaf>" + words(rng, 6) + "</div></div></div></div>")
    return page("Nested", css, body + "\n" + "\n".join(blocks))


def big(rng):
    rules = []
    for i in range(1500):
        hue = (i * 37) % 360
        rules.append(f".c{i}{{color:hsl({hue},60%,30%);padding:{i % 5}px}} div.g{i % 60} > span.c{i}{{background:hsl({hue},70%,92%)}}")
    css = "body{font-family:sans-serif;font-size:12px}" + "".join(rules)
    parts = []
    n = 0
    for g in range(1000):
        spans = []
        for _ in range(18):
            spans.append(f'<span class="c{n % 1500}">{rng.choice(WORDS)}</span>')
            n += 1
        parts.append(f'<div class="g{g % 60} row" id="r{g}">' + " ".join(spans) + "</div>")
    return page("Big", css, "\n".join(parts))


def script(rng):
    """A page built by JavaScript: 3,000 rows created, sorted and styled through the DOM."""
    body = """<h1>Built by script</h1><table id="t"></table><p id="sum"></p>
<script>
var rows = [], seed = 42;
function rnd() { seed = (seed * 1103515245 + 12345) & 0x7fffffff; return seed; }
for (var i = 0; i < 3000; i++) rows.push({ id: i, score: rnd() % 10000, name: 'row ' + (rnd() % 997).toString(36) });
rows.sort(function (a, b) { return a.score - b.score || a.id - b.id; });
var t = document.getElementById('t'), total = 0;
for (var i = 0; i < rows.length; i++) {
  var tr = document.createElement('tr');
  for (var k of ['id', 'name', 'score']) { var td = document.createElement('td'); td.textContent = rows[i][k]; tr.appendChild(td); }
  if (i % 2) tr.className = 'odd';
  t.appendChild(tr);
  total += rows[i].score;
}
document.getElementById('sum').textContent = document.querySelectorAll('tr.odd').length + ' odd rows, total ' + total;
</script>"""
    return page("Script", "body{font-family:sans-serif} td{padding:2px 12px;border-bottom:1px solid #ddd} .odd{background:#f4f4f4}", body)


def png(rng, w, h):
    """A small truecolour PNG with a random gradient, built by hand."""
    import struct, zlib
    a, b = [rng.randrange(256) for _ in range(3)], [rng.randrange(256) for _ in range(3)]
    raw = b""
    for y in range(h):
        raw += b"\0" + b"".join(bytes((a[c] + (b[c] - a[c]) * (x + y) // (w + h)) & 255 for c in range(3)) for x in range(w))
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b"")


def selectors(rng):
    """Style matching: 1,500 rules of mixed selector kinds against 4,000 elements."""
    rules = []
    for i in range(1500):
        c = f"#{rng.randrange(0x1000000):06x}"
        kind = i % 6
        sel = [f".c{i % 200}", f"div .c{i % 200} span", f"section > .c{i % 180}", f"[data-k=\"{i % 150}\"]", f"li.c{i % 90}:first-child", f"#s{i % 40} .c{i % 170} b"][kind]
        rules.append(f"{sel}{{color:{c};padding-left:{i % 5}px}}")
    parts = []
    for sct in range(40):
        items = []
        for j in range(100):
            k = sct * 100 + j
            items.append(f'<div class="c{k % 200} c{(k * 7) % 180}" data-k="{k % 150}"><span class="c{k % 170}">{words(rng, 3)} <b>{k}</b></span></div>')
        parts.append(f'<section id="s{sct}"><ul><li class="c{sct % 90}">first</li><li class="c{(sct + 1) % 90}">second</li></ul>' + "".join(items) + "</section>")
    return page("Selectors", "body{font:12px sans-serif}" + "".join(rules), "\n".join(parts))


def positioned(rng):
    """Painting order: 1,500 overlapping absolutely positioned boxes with z-index."""
    boxes = []
    for i in range(1500):
        x, y, w, h = rng.randrange(900), rng.randrange(4000), 40 + rng.randrange(200), 20 + rng.randrange(120)
        boxes.append(f'<div style="position:absolute;left:{x}px;top:{y}px;width:{w}px;height:{h}px;z-index:{rng.randrange(-5, 50)};'
                     f'background:#{rng.randrange(0x1000000):06x};border:{1 + i % 3}px solid #{rng.randrange(0x1000000):06x}">{i}</div>')
    return page("Positioned", "body{margin:0;font:11px sans-serif} #stage{position:relative;height:4200px}", '<div id="stage">' + "".join(boxes) + "</div>")


def inline(rng):
    """Inline layout: long paragraphs of nested spans, links and mixed font sizes."""
    paras = []
    for p in range(150):
        bits = []
        for i in range(120):
            w = words(rng, 2)
            bits.append([f"{w}", f"<b>{w}</b>", f'<a href="#x{i}">{w}</a>', f'<span style="font-size:{10 + i % 9}px">{w}</span>', f"<em><code>{w}</code></em>", f'<span class="hl">{w}</span>'][i % 6])
        paras.append("<p>" + " ".join(bits) + "</p>")
    return page("Inline", "body{font:14px/1.5 serif;margin:20px} .hl{background:#ff0;border:1px solid #cc0;padding:0 2px} a{color:#06c}", "\n".join(paras))


def images(rng):
    """Image decoding: 200 different PNGs embedded as data URIs."""
    import base64
    tags = []
    for i in range(200):
        data = base64.b64encode(png(rng, 48 + i % 5 * 8, 48)).decode()
        tags.append(f'<img alt="" width="{96 + i % 5 * 16}" height="96" src="data:image/png;base64,{data}">')
    return page("Images", "body{margin:8px} img{margin:2px;border:1px solid #888}", "".join(tags))


def forms(rng):
    """1,200 form controls."""
    rows = []
    for i in range(200):
        opts = "".join(f"<option>{words(rng, 1)}</option>" for _ in range(4))
        rows.append(f'<p><label>{words(rng, 2)} <input type="text" value="{words(rng, 2)}"></label> <input type="checkbox"{" checked" if i % 2 else ""}> '
                    f'<input type="radio" name="r{i // 4}"> <select>{opts}</select> <button type="button">{words(rng, 1)}</button> <textarea rows="1" cols="12">{words(rng, 3)}</textarea></p>')
    return page("Forms", "body{font:13px sans-serif}", '<form action="#">' + "\n".join(rows) + "</form>")


def compute(rng):
    """Pure JavaScript computation: a prime sieve, a sort, string building and JSON."""
    body = """<h1>Computed by script</h1><p id="out">not run</p>
<script>
var N = 200000, sieve = new Uint8Array(N + 1), primes = 0;
for (var i = 2; i <= N; i++) { if (!sieve[i]) { primes++; for (var j = i * 2; j <= N; j += i) sieve[j] = 1; } }
var seed = 7, a = [];
function rnd() { seed = (seed * 1103515245 + 12345) & 0x7fffffff; return seed; }
for (var i = 0; i < 40000; i++) a.push(rnd() % 1000000);
a.sort(function (x, y) { return x - y; });
var s = '', h = 0;
for (var i = 0; i < 20000; i++) s += (a[i] % 36).toString(36);
for (var i = 0; i < s.length; i++) h = (h * 31 + s.charCodeAt(i)) | 0;
var objs = []; for (var i = 0; i < 5000; i++) objs.push({ id: i, tags: ['a' + i % 7, 'b' + i % 11], v: a[i] / 3 });
var back = JSON.parse(JSON.stringify(objs)), sum = 0;
for (var i = 0; i < back.length; i++) sum += back[i].tags.length + back[i].id % 3;
function fib(n) { return n < 2 ? n : fib(n - 1) + fib(n - 2); }
document.getElementById('out').textContent = [primes, a[0], a[a.length - 1], h, sum, fib(22)].join(' ');
</script>"""
    return page("Compute", "body{font-family:sans-serif}", body)


def query(rng):
    """DOM work from JavaScript: build 2,000 items with innerHTML, then query, restyle and measure them."""
    body = """<h1>Queried by script</h1><div id="list"></div><p id="out">not run</p>
<script>
var html = [];
for (var i = 0; i < 2000; i++) html.push('<div class="item k' + (i % 13) + '" data-n="' + i + '"><span>item ' + i + '</span> <a href="#' + i + '">link</a></div>');
var list = document.getElementById('list');
list.innerHTML = html.join('');
var hits = 0;
for (var k = 0; k < 13; k++) {
  var found = document.querySelectorAll('#list > .k' + k + ' a');
  hits += found.length;
  for (var i = 0; i < found.length; i += 3) found[i].parentNode.classList.add('on');
}
var on = list.getElementsByClassName('on'), wide = 0;
for (var i = 0; i < on.length; i += 20) { on[i].style.fontWeight = 'bold'; if (getComputedStyle(on[i]).display === 'block') wide++; }
var removed = 0;
for (var i = list.children.length - 1; i >= 0; i -= 7) { list.removeChild(list.children[i]); removed++; }
document.getElementById('out').textContent = [hits, on.length, wide, removed, list.children.length, list.textContent.length].join(' ');
</script>"""
    return page("Query", "body{font:12px sans-serif} .item{padding:1px 4px} .on{background:#def}", body)

PAGES = {
    "blank": blank, "article": article, "table": table, "floats": floats, "nested": nested, "big": big, "script": script,
    "selectors": selectors, "positioned": positioned, "inline": inline, "images": images, "forms": forms, "compute": compute, "query": query,
}


def main():
    out = Path(sys.argv[1] if len(sys.argv) > 1 else Path(__file__).parent / "pages")
    out.mkdir(parents=True, exist_ok=True)
    for name, fn in PAGES.items():
        html = fn(random.Random(name))
        (out / f"{name}.html").write_text(html, encoding="utf-8")
        print(f"{name}.html  {len(html) / 1024:.0f} KB")


if __name__ == "__main__":
    main()
