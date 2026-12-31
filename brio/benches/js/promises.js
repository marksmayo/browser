// Promises and async functions: chains, all, race, and errors caught along the way.
const soon = (v) => new Promise((resolve) => resolve(v));
async function item(i) {
  const a = await soon(i);
  const b = await soon(a * 2);
  if (b % 7 === 0) throw new Error("seven");
  return b + 1;
}
async function batch(from, n) {
  const jobs = [];
  for (let i = from; i < from + n; i++) jobs.push(item(i).catch(() => -1));
  const all = await Promise.all(jobs);
  return all.reduce((a, b) => a + b, 0);
}
let total = 0;
let settled = 0;
async function main() {
  for (let round = 0; round < 20; round++) {
    total += await batch(round * 10, 30);
    const first = await Promise.race([soon(round), soon(round + 1)]);
    const both = await Promise.allSettled([item(7), item(round + 1)]);
    settled += first + both.filter((r) => r.status === "fulfilled").length;
  }
  let chain = Promise.resolve(0);
  for (let i = 0; i < 400; i++) chain = chain.then((v) => v + i);
  total += await chain;
}
// The work is done by the jobs that are left when the script ends: `check` is called after them.
let result = null;
main().then(() => {
  result = total + ":" + settled;
});
function check() {
  if (result !== "192966:208") throw new Error("promises: wrong result " + result);
}
