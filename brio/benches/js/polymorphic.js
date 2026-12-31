// One place in the code meeting objects of many kinds: shapes drawn, with their properties in different orders.
class Circle {
  constructor(r) {
    this.r = r;
  }
  area() {
    return 3 * this.r * this.r;
  }
}
class Square {
  constructor(side) {
    this.side = side;
  }
  area() {
    return this.side * this.side;
  }
}
class Box {
  constructor(w, h) {
    this.w = w;
    this.h = h;
  }
  area() {
    return this.w * this.h;
  }
}
class Triangle {
  constructor(base, h) {
    this.h = h;
    this.base = base;
  }
  area() {
    return (this.base * this.h) / 2;
  }
}
const plain = (kind, size) => {
  switch (kind) {
    case 0:
      return { size, kind, area: () => size };
    case 1:
      return { kind, size, extra: true, area: () => size * 2 };
    case 2:
      return { area: () => size * 3, size, kind };
    default:
      return { kind, area: () => size * 4, tag: "t", size };
  }
};

const shapes = [];
for (let i = 0; i < 600; i++) {
  const n = (i % 9) + 1;
  switch (i % 8) {
    case 0: shapes.push(new Circle(n)); break;
    case 1: shapes.push(new Square(n)); break;
    case 2: shapes.push(new Box(n, n + 1)); break;
    case 3: shapes.push(new Triangle(n, 4)); break;
    default: shapes.push(plain(i % 4, n));
  }
}
let area = 0;
let sizes = 0;
for (let round = 0; round < 25; round++) {
  for (const s of shapes) {
    area += s.area();
    sizes += s.size === undefined ? 0 : s.size;
  }
}
// The same, where each place sees one kind only.
let alone = 0;
const circles = shapes.filter((s) => s instanceof Circle);
for (let round = 0; round < 200; round++) for (const c of circles) alone += c.r;
const result = [area, sizes, alone].join(",");
if (result !== "420550,37650,75600") throw new Error("polymorphic: wrong result " + result);
