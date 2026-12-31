// Generators, iterators, spread and destructuring: lazy pipelines over streams of numbers.
function* naturals(from) {
  let n = from;
  while (true) yield n++;
}
function* take(n, it) {
  let i = 0;
  for (const v of it) {
    if (i++ >= n) return;
    yield v;
  }
}
function* map(f, it) {
  for (const v of it) yield f(v);
}
function* filter(f, it) {
  for (const v of it) if (f(v)) yield v;
}
function* pairs(it) {
  let prev;
  let first = true;
  for (const v of it) {
    if (!first) yield [prev, v];
    prev = v;
    first = false;
  }
}
class Range {
  constructor(from, to) {
    this.from = from;
    this.to = to;
  }
  [Symbol.iterator]() {
    let at = this.from;
    const end = this.to;
    return { next: () => (at < end ? { value: at++, done: false } : { value: undefined, done: true }) };
  }
}

let sum = 0;
for (let round = 0; round < 12; round++) {
  const odd = filter((n) => n % 2 === 1, naturals(round));
  const squares = map((n) => n * n, odd);
  for (const [a, b] of pairs(take(200, squares))) sum += b - a;
  const [first, second, ...rest] = new Range(round, round + 50);
  sum += first + second + rest.length;
  const merged = [...new Range(0, 40), ...take(40, naturals(100))];
  const { length, 0: head, [length - 1]: tail } = merged;
  sum += length + head + tail;
}
const result = sum;
if (result !== 1961508) throw new Error("generators: wrong result " + result);
