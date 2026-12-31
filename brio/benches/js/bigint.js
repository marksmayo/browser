// Whole numbers of any size: factorials, Fibonacci far along, powers under a modulus, and their digits.
function factorial(n) {
  let f = 1n;
  for (let i = 2n; i <= n; i++) f *= i;
  return f;
}
function fib(n) {
  let a = 0n;
  let b = 1n;
  for (let i = 0; i < n; i++) [a, b] = [b, a + b];
  return a;
}
function power(base, exp, mod) {
  let r = 1n;
  base %= mod;
  while (exp > 0n) {
    if (exp & 1n) r = (r * base) % mod;
    base = (base * base) % mod;
    exp >>= 1n;
  }
  return r;
}
const f = factorial(150n);
const digits = f.toString().length;
let sum = 0;
for (const d of fib(600).toString()) sum += Number(d);
const m = 2n ** 127n - 1n;
let chain = 3n;
for (let i = 0; i < 60; i++) chain = power(chain + BigInt(i), 65537n, m);
const halves = BigInt.asUintN(64, f >> 200n) ^ BigInt.asIntN(32, chain);
const result = [digits, sum, chain.toString(36), halves.toString(16), (f / factorial(148n)).toString()].join(",");
if (result !== "263,540,7e3kl97ueuvrfcew3fileyf1o,-ea1297e128e18c7a,22350") throw new Error("bigint: wrong result " + result);
