// Spawn COUNT tasks that each yield to the scheduler twice, then count them.
//     tasks COUNT YIELD
//     tasks timer YIELD
// YIELD names one of the yields below. The scoreboard passes the one that
// yields.json marks as chosen; yield_candidates.luau measures all of them.
// With eight tasks or fewer the order of the steps is printed as well, which
// shows whether every yield really let the other tasks run.
// `timer` is the other probe: one task sets a 5 ms timer and then does
// nothing but yield for 0.2 s. A yield that lets due timers run has the
// timer fire during that loop; `timer_seconds=none` says it did not.
import { scheduler } from "node:timers/promises";

const yields = {
  microtask: () => null,
  immediate: () => new Promise((resolve) => setImmediate(resolve)),
  timeout0: () => new Promise((resolve) => setTimeout(resolve, 0)),
  next_tick: () => new Promise((resolve) => process.nextTick(resolve)),
  scheduler_yield: () => scheduler.yield(),
};
const mode = process.argv[2];
const turn = yields[process.argv[3]];
if (mode === "timer" && turn) {
  let fired = null;
  let turns = 0;
  const began = performance.now();
  setTimeout(() => { fired = performance.now() - began; }, 5);
  while (performance.now() - began < 200) {
    turns += 1;
    await turn();
  }
  const loop = ((performance.now() - began) / 1000).toFixed(6);
  console.log(`yields=${turns} loop_seconds=${loop} timer_seconds=${fired === null ? "none" : (fired / 1000).toFixed(6)}`);
  process.exit(0);
}
const count = Number(mode);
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
