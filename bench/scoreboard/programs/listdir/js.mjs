// List a directory 20 times; report the entry count and the time per listing.
import fs from "node:fs";

let entries = 0;
const started = performance.now();
for (let i = 0; i < 20; i++) {
  entries = fs.readdirSync(process.argv[2]).length;
}
console.log(`entries=${entries} seconds=${((performance.now() - started) / 1000 / 20).toFixed(6)}`);
