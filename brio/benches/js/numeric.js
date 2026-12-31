// Floating point arithmetic in tight loops: an n-body simulation and a Mandelbrot set.
function bodies() {
  const list = [];
  for (let i = 0; i < 5; i++) {
    list.push({ x: i, y: i * 0.5, z: -i, vx: 0.01 * i, vy: -0.02 * i, vz: 0.005, mass: 1 + i * 0.1 });
  }
  return list;
}

function advance(list, dt) {
  const n = list.length;
  for (let i = 0; i < n; i++) {
    const a = list[i];
    for (let j = i + 1; j < n; j++) {
      const b = list[j];
      const dx = a.x - b.x, dy = a.y - b.y, dz = a.z - b.z;
      const d2 = dx * dx + dy * dy + dz * dz + 0.01;
      const mag = dt / (d2 * Math.sqrt(d2));
      a.vx -= dx * b.mass * mag; a.vy -= dy * b.mass * mag; a.vz -= dz * b.mass * mag;
      b.vx += dx * a.mass * mag; b.vy += dy * a.mass * mag; b.vz += dz * a.mass * mag;
    }
  }
  for (const b of list) {
    b.x += dt * b.vx; b.y += dt * b.vy; b.z += dt * b.vz;
  }
}

function mandelbrot(size) {
  let inside = 0;
  for (let py = 0; py < size; py++) {
    for (let px = 0; px < size; px++) {
      const cx = (px / size) * 3 - 2, cy = (py / size) * 2 - 1;
      let x = 0, y = 0, i = 0;
      while (i < 50 && x * x + y * y < 4) {
        const t = x * x - y * y + cx;
        y = 2 * x * y + cy;
        x = t;
        i++;
      }
      if (i === 50) inside++;
    }
  }
  return inside;
}

const list = bodies();
for (let step = 0; step < 400; step++) advance(list, 0.01);
const inside = mandelbrot(48);
if (!(Math.abs(list[0].x) < 100) || inside !== 615) throw new Error("numeric: wrong result " + list[0].x + " " + inside);
