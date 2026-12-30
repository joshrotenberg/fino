// fib(32) by naive recursion: function calls, comparisons and additions.
function fib(n) {
  if (n < 2) return n;
  return fib(n - 1) + fib(n - 2);
}

const started = performance.now();
const result = fib(32);
console.log(`result=${result} seconds=${((performance.now() - started) / 1000).toFixed(6)}`);
