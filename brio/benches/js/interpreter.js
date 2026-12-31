// A program that runs programs: a small stack machine counts primes and sums a series.
const PUSH = 0, LOAD = 1, STORE = 2, ADD = 3, SUB = 4, MUL = 5, MOD = 6, LESS = 7, JUMP = 8, UNLESS = 9, HALT = 10, EQ = 11;

// Text to numbers: a word ending in a colon names a place, and a word beginning with one goes there.
function assemble(text) {
  const ops = { PUSH, LOAD, STORE, ADD, SUB, MUL, MOD, LESS, JUMP, UNLESS, HALT, EQ };
  const words = text.split(/\s+/).filter(Boolean);
  const places = {};
  let at = 0;
  for (const w of words) {
    if (w.endsWith(":")) places[w.slice(0, -1)] = at;
    else at++;
  }
  const code = [];
  for (const w of words) {
    if (w.endsWith(":")) continue;
    code.push(w in ops ? ops[w] : w.startsWith(":") ? places[w.slice(1)] : Number(w));
  }
  return code;
}

function run(code, vars) {
  const stack = [];
  let pc = 0;
  let steps = 0;
  for (;;) {
    steps++;
    switch (code[pc++]) {
      case PUSH: stack.push(code[pc++]); break;
      case LOAD: stack.push(vars[code[pc++]]); break;
      case STORE: vars[code[pc++]] = stack.pop(); break;
      case ADD: { const b = stack.pop(); stack.push(stack.pop() + b); break; }
      case SUB: { const b = stack.pop(); stack.push(stack.pop() - b); break; }
      case MUL: { const b = stack.pop(); stack.push(stack.pop() * b); break; }
      case MOD: { const b = stack.pop(); stack.push(stack.pop() % b); break; }
      case LESS: { const b = stack.pop(); stack.push(stack.pop() < b ? 1 : 0); break; }
      case EQ: { const b = stack.pop(); stack.push(stack.pop() === b ? 1 : 0); break; }
      case JUMP: pc = code[pc]; break;
      case UNLESS: { const to = code[pc++]; if (stack.pop() === 0) pc = to; break; }
      case HALT: return steps;
      default: throw new Error("bad code " + code[pc - 1]);
    }
  }
}

// Variables: 0 n, 1 limit, 2 count, 3 d, 4 prime.
const primes = assemble(`
  PUSH 2 STORE 0
  outer: LOAD 0 LOAD 1 LESS UNLESS :end
    PUSH 1 STORE 4  PUSH 2 STORE 3
    inner: LOAD 3 LOAD 3 MUL  LOAD 0 PUSH 1 ADD  LESS UNLESS :counted
      LOAD 0 LOAD 3 MOD PUSH 0 EQ UNLESS :next
      PUSH 0 STORE 4 JUMP :counted
      next: LOAD 3 PUSH 1 ADD STORE 3 JUMP :inner
    counted: LOAD 2 LOAD 4 ADD STORE 2
    LOAD 0 PUSH 1 ADD STORE 0 JUMP :outer
  end: HALT`);
const v1 = [0, 1200, 0, 0, 0];
const steps1 = run(primes, v1);

// Variables: 0 i, 1 sum.
const series = assemble(`
  PUSH 0 STORE 0 PUSH 0 STORE 1
  again: LOAD 0 PUSH 5000 LESS UNLESS :end
    LOAD 1  LOAD 0 LOAD 0 MUL PUSH 7 MOD  ADD STORE 1
    LOAD 0 PUSH 1 ADD STORE 0 JUMP :again
  end: HALT`);
const v2 = [0, 0];
const steps2 = run(series, v2);
const result = [v1[2], steps1, v2[1], steps2, primes.length].join(",");
if (result !== "196,147864,9997,85009,74") throw new Error("interpreter: wrong result " + result);
