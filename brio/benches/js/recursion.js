// Calls that call themselves: Fibonacci, Ackermann, the towers of Hanoi, and a tree built and walked.
function fib(n) {
  return n < 2 ? n : fib(n - 1) + fib(n - 2);
}
function ackermann(m, n) {
  if (m === 0) return n + 1;
  if (n === 0) return ackermann(m - 1, 1);
  return ackermann(m - 1, ackermann(m, n - 1));
}
let moves = 0;
function hanoi(n, from, to, via) {
  if (n === 0) return;
  hanoi(n - 1, from, via, to);
  moves++;
  hanoi(n - 1, via, to, from);
}
function tree(depth) {
  return depth === 0 ? { left: null, right: null, value: 1 } : { left: tree(depth - 1), right: tree(depth - 1), value: depth };
}
function total(node) {
  return node === null ? 0 : node.value + total(node.left) + total(node.right);
}
const height = (node) => (node === null ? 0 : 1 + Math.max(height(node.left), height(node.right)));

const f = fib(20);
const a = ackermann(2, 60) + ackermann(3, 3);
hanoi(12, "a", "c", "b");
const grown = tree(11);
const result = [f, a, moves, total(grown), height(grown)].join(",");
if (result !== "6765,184,4095,6131,12") throw new Error("recursion: wrong result " + result);
