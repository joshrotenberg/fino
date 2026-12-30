// Run /bin/true 200 times, one after another, waiting for each to exit.
let ok = 0;
const started = performance.now();
for (let i = 0; i < 200; i++) {
  if (Bun.spawnSync(["/bin/true"]).exitCode === 0) ok += 1;
}
console.log(`ok=${ok} seconds=${((performance.now() - started) / 1000).toFixed(6)}`);
