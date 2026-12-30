// 30,000,000 iterations of a numeric for loop with a modulo, a multiply and an add.
const started = performance.now();
let sum = 0;
for (let i = 1; i <= 30000000; i++) {
  sum += (i % 7) * 0.5;
}
console.log(`result=${sum.toFixed(1)} seconds=${((performance.now() - started) / 1000).toFixed(6)}`);
