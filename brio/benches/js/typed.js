// Typed arrays: a sieve in bytes, matrices of doubles multiplied, a view over mixed fields, and a hash.
const N = 30000;
const sieve = new Uint8Array(N);
let primes = 0;
for (let i = 2; i < N; i++) {
  if (sieve[i] === 0) {
    primes++;
    for (let j = i * 2; j < N; j += i) sieve[j] = 1;
  }
}

const S = 28;
const a = new Float64Array(S * S);
const b = new Float64Array(S * S);
const c = new Float64Array(S * S);
for (let i = 0; i < S * S; i++) {
  a[i] = (i % 7) + 0.5;
  b[i] = (i % 5) - 1.25;
}
for (let i = 0; i < S; i++) {
  for (let j = 0; j < S; j++) {
    let sum = 0;
    for (let k = 0; k < S; k++) sum += a[i * S + k] * b[k * S + j];
    c[i * S + j] = sum;
  }
}
let trace = 0;
for (let i = 0; i < S; i++) trace += c[i * S + i];

// Records of a byte, a short, an int and a double, written and read back in both byte orders.
const buffer = new ArrayBuffer(15 * 400);
const view = new DataView(buffer);
for (let i = 0; i < 400; i++) {
  const at = i * 15;
  view.setUint8(at, i & 255);
  view.setInt16(at + 1, -i, true);
  view.setUint32(at + 3, i * 2654435761, false);
  view.setFloat64(at + 7, i / 3, true);
}
let read = 0;
for (let i = 0; i < 400; i++) {
  const at = i * 15;
  read += view.getUint8(at) + view.getInt16(at + 1, true) + (view.getUint32(at + 3, false) % 1000) + Math.floor(view.getFloat64(at + 7, true));
}

const bytes = new Uint8Array(buffer);
let hash = 0x811c9dc5;
for (let i = 0; i < bytes.length; i++) hash = Math.imul(hash ^ bytes[i], 16777619) >>> 0;
const words = new Uint32Array(buffer, 0, 1500);
const sorted = words.slice().sort();
const copy = new Int16Array(64);
copy.set(new Int16Array(buffer, 0, 32), 16);

const result = [primes, trace, read, hash, sorted[750], copy[40]].join(",");
if (result !== "3245,2044,190179,534217413,1479191210,-22822") throw new Error("typed: wrong result " + result);
