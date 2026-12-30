// Spawn COUNT tasks that each yield to the scheduler twice, then count them.
//     tasks COUNT YIELD
// YIELD names one of the yields below. The scoreboard passes the one that
// yields.json marks as chosen; yield_candidates.py measures all of them.
// With eight tasks or fewer the order of the steps is printed as well, which
// shows whether every yield really let the other tasks run.
import { scheduler } from "node:timers/promises";

const yields = {
  microtask: () => null,
  immediate: () => new Promise((resolve) => setImmediate(resolve)),
  timeout0: () => new Promise((resolve) => setTimeout(resolve, 0)),
  next_tick: () => new Promise((resolve) => process.nextTick(resolve)),
  scheduler_yield: () => scheduler.yield(),
};
const count = Number(process.argv[2]);
const turn = yields[process.argv[3]];
if (!Number.isInteger(count) || !turn) throw new Error("usage: tasks COUNT YIELD");

const trace = count <= 8 ? [] : null;
let done = 0;
let finished;
const started = performance.now();
const tasks = [];
for (let index = 1; index <= count; index++) {
  tasks.push((async () => {
    if (trace) trace.push("a" + index);
    await turn();
    if (trace) trace.push("b" + index);
    await turn();
    if (trace) trace.push("c" + index);
    done += 1;
    if (done === count) finished = performance.now();
  })());
}
await Promise.all(tasks);
console.log(`done=${done} seconds=${((finished - started) / 1000).toFixed(6)}`);
if (trace) console.log("order=" + trace.join(","));
