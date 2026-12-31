// Closures and many short-lived objects: a binary search tree built and walked by callbacks,
// which keeps the garbage collector busy.
function node(key, left, right) {
  return { key, left, right };
}

function insert(tree, key) {
  if (tree === null) return node(key, null, null);
  if (key < tree.key) return node(tree.key, insert(tree.left, key), tree.right);
  if (key > tree.key) return node(tree.key, tree.left, insert(tree.right, key));
  return tree;
}

function walk(tree, visit) {
  if (tree === null) return;
  walk(tree.left, visit);
  visit(tree.key);
  walk(tree.right, visit);
}

function counter() {
  let n = 0, last = -1, ordered = true;
  return {
    visit: (k) => {
      if (k <= last) ordered = false;
      last = k;
      n++;
    },
    result: () => (ordered ? n : -1),
  };
}

let tree = null;
let key = 7;
for (let i = 0; i < 1500; i++) {
  key = (key * 7919 + 13) % 10007;
  tree = insert(tree, key);
}
const c = counter();
walk(tree, c.visit);
const compose = (...fs) => (x) => fs.reduceRight((acc, f) => f(acc), x);
const inc = (x) => x + 1, dbl = (x) => x * 2;
let acc = 0;
for (let i = 0; i < 2000; i++) acc = compose(inc, dbl, inc)(acc) % 100003;

if (c.result() !== 1500 || acc === 0) throw new Error("closures: wrong result " + c.result());
