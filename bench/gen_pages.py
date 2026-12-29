#!/usr/bin/env python3
"""Generate the benchmark page corpus (deterministic, no network).

Every page sticks to HTML/CSS that all four browsers render the same way
(no JavaScript, flexbox or grid), so the comparison is like for like.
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


PAGES = {"blank": blank, "article": article, "table": table, "floats": floats, "nested": nested, "big": big, "script": script}


def main():
    out = Path(sys.argv[1] if len(sys.argv) > 1 else Path(__file__).parent / "pages")
    out.mkdir(parents=True, exist_ok=True)
    for name, fn in PAGES.items():
        html = fn(random.Random(name))
        (out / f"{name}.html").write_text(html, encoding="utf-8")
        print(f"{name}.html  {len(html) / 1024:.0f} KB")


if __name__ == "__main__":
    main()
