// Properties that are code: getters and setters, properties defined with their flags, and proxies.
class Temperature {
  #celsius = 0;
  get celsius() {
    return this.#celsius;
  }
  set celsius(v) {
    this.#celsius = v;
  }
  get fahrenheit() {
    return (this.#celsius * 9) / 5 + 32;
  }
  set fahrenheit(v) {
    this.#celsius = ((v - 32) * 5) / 9;
  }
  static of(c) {
    const t = new Temperature();
    t.celsius = c;
    return t;
  }
}
let warm = 0;
const t = Temperature.of(0);
for (let i = 0; i < 6000; i++) {
  t.fahrenheit = i % 212;
  warm += t.celsius > 50 ? 1 : 0;
}

const record = {};
for (let i = 0; i < 300; i++) {
  Object.defineProperty(record, "p" + i, { value: i, enumerable: i % 2 === 0, writable: i % 3 === 0, configurable: true });
}
const seen = Object.keys(record).length;
const frozen = Object.freeze({ a: 1, b: { c: 2 } });
let kept = 0;
for (let i = 0; i < 2000; i++) {
  frozen.a = i;
  kept += frozen.a;
}

// An object that counts what is asked of it and answers for names it does not have.
const asked = { get: 0, set: 0, has: 0 };
const counted = new Proxy(
  { x: 1, y: 2 },
  {
    get(target, key, receiver) {
      asked.get++;
      return key in target ? Reflect.get(target, key, receiver) : String(key).length;
    },
    set(target, key, value, receiver) {
      asked.set++;
      return Reflect.set(target, key, value * 2, receiver);
    },
    has(target, key) {
      asked.has++;
      return key !== "hidden" && Reflect.has(target, key);
    },
  },
);
let through = 0;
for (let i = 0; i < 4000; i++) {
  counted.x = i;
  through += counted.x + counted.y + counted.nothing;
  if ("hidden" in counted) through += 1000000;
  if ("x" in counted) through += 1;
}
const result = [warm, seen, kept, through, asked.get, asked.set, asked.has, Reflect.ownKeys(record).length].join(",");
if (result !== "2492,150,2000,16036000,12000,4000,8000,300") throw new Error("proxies: wrong result " + result);
