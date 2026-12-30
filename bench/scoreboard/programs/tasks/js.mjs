// Spawn N tasks that each yield to the event loop twice, then count them.
const count = Number(process.argv[2]);
if (!Number.isInteger(count)) throw new Error("usage: tasks COUNT");

const turn = () => new Promise((resolve) => setImmediate(resolve));
let done = 0;
const started = performance.now();
const tasks = [];
for (let i = 0; i < count; i++) {
  tasks.push((async () => {
    await turn();
    await turn();
    done += 1;
  })());
}
await Promise.all(tasks);
console.log(`done=${done} seconds=${((performance.now() - started) / 1000).toFixed(6)}`);
