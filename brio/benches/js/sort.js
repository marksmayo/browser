// Sorting: numbers by a comparison, records by two keys, words as text, and looking things up after.
let seed = 42;
const next = () => (seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0);

const numbers = [];
for (let i = 0; i < 3000; i++) numbers.push(next() % 100000);
const up = numbers.slice().sort((a, b) => a - b);
const down = numbers.slice().sort((a, b) => b - a);

const people = [];
for (let i = 0; i < 1500; i++) people.push({ name: "n" + (next() % 400), age: next() % 90, id: i });
people.sort((a, b) => a.age - b.age || (a.name < b.name ? -1 : a.name > b.name ? 1 : 0) || a.id - b.id);

const words = [];
for (let i = 0; i < 1500; i++) words.push((next() % 46656).toString(36));
words.sort();

function find(sorted, want) {
  let lo = 0;
  let hi = sorted.length - 1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (sorted[mid] === want) return mid;
    if (sorted[mid] < want) lo = mid + 1;
    else hi = mid - 1;
  }
  return -1;
}
let found = 0;
for (let i = 0; i < 3000; i += 3) if (find(up, numbers[i]) >= 0) found++;

const unique = up.filter((n, i) => i === 0 || up[i - 1] !== n).length;
const result = [up[0], up[1500], down[0], people[0].id, people[1499].age, words[0], words[1499], found, unique].join(",");
if (result !== "6,50278,99885,1184,88,10n,zz0,1000,2956") throw new Error("sort: wrong result " + result);
