// Arrays and collections: sorting records, map, filter and reduce, Map and Set lookups.
let seed = 42;
function next() {
  seed = (seed * 16807) % 2147483647;
  return seed;
}

const records = [];
for (let i = 0; i < 2000; i++) records.push({ id: i, group: next() % 20, score: next() % 1000 });

const sorted = records.slice().sort((a, b) => a.score - b.score || a.id - b.id);
const top = records.filter((r) => r.score > 900).map((r) => r.id);
const sum = records.reduce((acc, r) => acc + r.score, 0);

const byGroup = new Map();
for (const r of records) {
  const list = byGroup.get(r.group);
  if (list) list.push(r);
  else byGroup.set(r.group, [r]);
}
const seen = new Set();
for (const r of records) seen.add(r.score);

const numbers = new Float64Array(4000);
for (let i = 0; i < numbers.length; i++) numbers[i] = next() / 2147483647;
numbers.sort();

if (sorted[0].score > sorted[1999].score || byGroup.size !== 20 || !(numbers[0] <= numbers[3999]) || top.length + sum + seen.size === 0)
  throw new Error("arrays: wrong result");
