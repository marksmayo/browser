// Errors: thrown and caught in loops, passed up through calls, of kinds of the program's own, with finally.
class NotFound extends Error {
  constructor(key) {
    super("no " + key);
    this.name = "NotFound";
    this.key = key;
  }
}
class Refused extends Error {}

const store = new Map();
for (let i = 0; i < 100; i += 2) store.set("k" + i, i);

function read(key) {
  if (!store.has(key)) throw new NotFound(key);
  const v = store.get(key);
  if (v % 10 === 0) throw new Refused("ten");
  return v;
}
function deep(n, key) {
  if (n === 0) return read(key);
  try {
    return deep(n - 1, key) + 1;
  } finally {
    cleaned++;
  }
}

let cleaned = 0;
let missing = 0;
let refused = 0;
let sum = 0;
for (let round = 0; round < 60; round++) {
  for (let i = 0; i < 100; i++) {
    try {
      sum += deep(i % 5, "k" + i);
    } catch (e) {
      if (e instanceof NotFound) missing += e.key.length;
      else if (e instanceof Refused) refused++;
      else throw e;
    }
  }
}
let typed = 0;
for (let i = 0; i < 2000; i++) {
  try {
    if (i % 3 === 0) null.x;
    else if (i % 3 === 1) undefinedName;
    else JSON.parse("{");
  } catch (e) {
    typed += e instanceof TypeError ? 1 : e instanceof ReferenceError ? 10 : e instanceof SyntaxError ? 100 : 1000;
  }
}
const result = [sum, missing, refused, cleaned, typed].join(",");
if (result !== "126000,8700,600,12000,73937") throw new Error("exceptions: wrong result " + result);
