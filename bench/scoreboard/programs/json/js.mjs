// Decode a JSON document ITERATIONS times, encode it ITERATIONS times, and
// write the last encoding to OUTPUT so the harness can compare it with INPUT.
import fs from "node:fs";
const [input, output, count] = process.argv.slice(2);
const iterations = Number(count);

const text = fs.readFileSync(input, "utf8");
let value, encoded;
const started = performance.now();
for (let i = 0; i < iterations; i++) value = JSON.parse(text);
const decoded = performance.now();
for (let i = 0; i < iterations; i++) encoded = JSON.stringify(value);
const finished = performance.now();
fs.writeFileSync(output, encoded);
const seconds = (from, to) => ((to - from) / 1000).toFixed(6);
console.log(`bytes=${Buffer.byteLength(text)} decode_seconds=${seconds(started, decoded)} encode_seconds=${seconds(decoded, finished)}`);
