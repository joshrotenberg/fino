// Write a 100 MiB buffer to PATH, then read it back; time each call.
import fs from "node:fs";
const path = process.argv[2];

const data = Buffer.alloc(100 * 1024 * 1024, "0123456789abcdef");
const started = performance.now();
fs.writeFileSync(path, data);
const written = performance.now();
const back = fs.readFileSync(path);
const finished = performance.now();
const seconds = (from, to) => ((to - from) / 1000).toFixed(6);
console.log(`bytes=${back.length} same=${back.equals(data)} write_seconds=${seconds(started, written)} read_seconds=${seconds(written, finished)}`);
