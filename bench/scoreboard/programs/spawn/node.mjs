// Run /bin/true 200 times, one after another, waiting for each to exit.
import { spawnSync } from "node:child_process";

let ok = 0;
const started = performance.now();
for (let i = 0; i < 200; i++) {
  if (spawnSync("/bin/true").status === 0) ok += 1;
}
console.log(`ok=${ok} seconds=${((performance.now() - started) / 1000).toFixed(6)}`);
