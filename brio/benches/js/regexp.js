// Regular expressions over a log: matching, capturing groups, global search and tests.
const lines = [];
for (let i = 0; i < 300; i++) {
  const level = ["INFO", "WARN", "ERROR", "DEBUG"][i % 4];
  lines.push(`2024-0${1 + (i % 9)}-1${i % 10}T12:${10 + (i % 50)}:00Z ${level} [worker-${i % 8}] request /api/v${1 + (i % 3)}/items/${i * 37} took ${i % 250}ms user=u${i}@example.com`);
}
const log = lines.join("\n");

const entry = /^(\d{4})-(\d{2})-(\d{2})T[\d:]+Z (\w+) \[([\w-]+)\] request (\/[\w/]+) took (\d+)ms/;
let slow = 0, errors = 0;
for (const line of lines) {
  const m = entry.exec(line);
  if (m === null) throw new Error("regexp: no match");
  if (+m[7] > 200) slow++;
  if (m[4] === "ERROR") errors++;
}

const emails = log.match(/[\w.]+@[\w.]+\.\w+/g);
const versions = new Set();
for (const m of log.matchAll(/\/api\/(v\d)\//g)) versions.add(m[1]);
let warned = 0;
for (const line of lines) if (/\bWARN\b.*worker-[0-3]/.test(line)) warned++;

if (slow !== 49 || errors !== 75 || emails.length !== 300 || versions.size !== 3 || warned !== 38)
  throw new Error("regexp: wrong result " + [slow, errors, emails.length, versions.size, warned]);
