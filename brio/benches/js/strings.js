// Text work as pages do it: building HTML, splitting, joining, searching and replacing.
const words = "the quick brown fox jumps over the lazy dog while seven wizards hex a quart of jam".split(" ");

let html = "";
for (let i = 0; i < 600; i++) {
  const w = words[i % words.length];
  html += `<li class="item-${i % 7}" data-id="${i}">${w.toUpperCase()} ${w.length}</li>`;
}

const parts = html.split("</li>");
let total = 0;
for (const p of parts) {
  const at = p.indexOf(">");
  if (at >= 0) total += p.slice(at + 1).trim().length;
}

const replaced = html.replaceAll("item-", "row-").replace(/data-id="(\d+)"/g, (_, n) => `id="r${n}"`);
const joined = parts.map((p) => p.toLowerCase()).join("|");
const padded = words.map((w) => w.padStart(8, ".")).join("");

if (total !== 3531 || !replaced.includes('id="r599"') || joined.length !== 23821 || padded.length !== 136)
  throw new Error("strings: wrong result " + total + " " + joined.length + " " + padded.length);
