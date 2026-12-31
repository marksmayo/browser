// Dates: days counted through years, written out and read back, all by the clock at Greenwich.
const start = Date.UTC(1999, 11, 31);
const day = 86400000;
let fridays13 = 0;
let leapDays = 0;
let text = 0;
for (let i = 0; i < 4000; i++) {
  const d = new Date(start + i * day);
  if (d.getUTCDate() === 13 && d.getUTCDay() === 5) fridays13++;
  if (d.getUTCMonth() === 1 && d.getUTCDate() === 29) leapDays++;
  if (i % 8 === 0) {
    const iso = d.toISOString();
    const back = new Date(iso);
    text += iso.length + (back.getTime() === d.getTime() ? 1 : 0) + Date.parse(iso.slice(0, 10)) / day - (start / day + i);
  }
}
const d = new Date(Date.UTC(2024, 0, 31, 23, 59, 59, 999));
d.setUTCMonth(d.getUTCMonth() + 1);
const rolled = d.toISOString();
const span = new Date(Date.UTC(2030, 5, 15)) - new Date(Date.UTC(1970, 0, 1));
const result = [fridays13, leapDays, text, rolled, span, new Date(8.64e15).toISOString(), String(new Date(NaN).getTime())].join(",");
if (result !== "18,3,12500,2024-03-02T23:59:59.999Z,1907712000000,+275760-09-13T00:00:00.000Z,NaN") throw new Error("dates: wrong result " + result);
