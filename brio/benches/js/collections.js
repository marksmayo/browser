// Map, Set and WeakMap: counting words, the ways through a graph, and sets put together.
const words = [];
let seed = 12345;
const next = () => (seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff);
for (let i = 0; i < 4000; i++) words.push("w" + (next() % 300));

const counts = new Map();
for (const w of words) counts.set(w, (counts.get(w) || 0) + 1);
let most = 0;
for (const [, n] of counts) if (n > most) most = n;

// A graph of 600 places, each with roads to three others; how far is each from the first?
const roads = new Map();
for (let i = 0; i < 600; i++) roads.set(i, [(i * 7 + 1) % 600, (i * 13 + 5) % 600, (i + 1) % 600]);
const far = new Map([[0, 0]]);
const queue = [0];
for (let at = 0; at < queue.length; at++) {
  const here = queue[at];
  for (const to of roads.get(here)) {
    if (!far.has(to)) {
      far.set(to, far.get(here) + 1);
      queue.push(to);
    }
  }
}
let furthest = 0;
far.forEach((d) => {
  if (d > furthest) furthest = d;
});

const evens = new Set();
const threes = new Set();
for (let i = 0; i < 3000; i++) {
  if (i % 2 === 0) evens.add(i);
  if (i % 3 === 0) threes.add(i);
}
const both = new Set([...evens].filter((n) => threes.has(n)));
const either = new Set([...evens, ...threes]);
for (let i = 0; i < 3000; i += 5) either.delete(i);

// Notes kept about objects without holding on to them.
const notes = new WeakMap();
const things = [];
for (let i = 0; i < 1500; i++) {
  const thing = { i };
  things.push(thing);
  notes.set(thing, i * 2);
}
let noted = 0;
for (const thing of things) noted += notes.get(thing);

const result = [counts.size, most, far.size, furthest, both.size, either.size, noted].join(",");
if (result !== "300,24,600,8,500,1600,2248500") throw new Error("collections: wrong result " + result);
