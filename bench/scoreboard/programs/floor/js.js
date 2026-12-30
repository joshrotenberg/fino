// 10,000,000 calls of Math.floor on a non-integer argument.
const started = performance.now();
let sum = 0;
for (let i = 1; i <= 10000000; i++) {
  sum += Math.floor(i / 3);
}
console.log(`result=${sum.toFixed(0)} seconds=${((performance.now() - started) / 1000).toFixed(6)}`);
