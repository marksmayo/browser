// JSON as web APIs send it: build a document, write it out and read it back.
const items = [];
for (let i = 0; i < 300; i++) {
  items.push({
    id: i,
    name: "Item number " + i,
    price: Math.round(i * 13.7) / 10,
    tags: ["new", "sale", "blue", "large"].slice(0, 1 + (i % 4)),
    stock: { warehouse: "w" + (i % 5), count: (i * 7) % 31, available: i % 3 !== 0 },
    note: i % 10 === 0 ? 'Quote "this" and a\nnew line' : null,
  });
}
const doc = { page: 1, total: items.length, items };

const text = JSON.stringify(doc);
const back = JSON.parse(text);
const pretty = JSON.stringify(back, null, 2);
const again = JSON.parse(pretty, (k, v) => (k === "price" ? Math.round(v) : v));

if (back.items.length !== 300 || again.items[299].price !== 410 || text.length !== 43338)
  throw new Error("json: wrong result " + text.length + " " + again.items[299].price);
