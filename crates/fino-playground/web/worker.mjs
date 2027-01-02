// Runs scripts away from the page, so that the page can end one that hangs.
import createFino from './fino-playground.js';
import { load, place } from './fino.mjs';

const HOME = '/home/ada/demo';
const OUTPUT_LIMIT = 1024 * 1024;
const TIMEOUT = 5;
// The browser frees the memory of finished runs when it likes. After runs that
// took this much together, the page replaces the worker, which frees it at once.
const USED_LIMIT = 128 * 1024 * 1024;

// Each run has an instance of its own, so nothing that a script writes is there
// for the next one. The next instance is made while the reader looks at the
// result, and the module is compiled only once.
const compiled = WebAssembly.compileStreaming(fetch(new URL('./fino_playground.wasm', import.meta.url)));
const instance = () => new Promise((resolve, reject) => {
  let memory;
  load(createFino, {
    instantiateWasm(imports, receive) {
      compiled.then((module) => WebAssembly.instantiate(module, imports).then((made) => {
        memory = Object.values(made.exports).find((value) => value instanceof WebAssembly.Memory);
        receive(made, module);
      })).catch(reject);
      return {};
    },
  }).then((fino) => resolve({ ...fino, size: () => memory.buffer.byteLength + fino.fileBytes() }), reject);
});
const failed = (error) => postMessage({ type: 'failed', message: String(error?.message ?? error) });

let used = 0;
let next = compiled.then(instance);
next.then(() => postMessage({ type: 'ready' }), failed);

onmessage = async ({ data }) => {
  const decoders = { stdout: new TextDecoder(), stderr: new TextDecoder() };
  let room = OUTPUT_LIMIT;
  try {
    const fino = await next;
    place(fino.FS, HOME, { ...data.files, [data.path]: data.source });
    fino.FS.chdir(HOME);
    const start = performance.now();
    const status = fino.run({ ...data, timeout: TIMEOUT, env: { HOME, PATH: '/usr/bin:/bin' } }, (stream, bytes) => {
      if (room <= 0) return;
      room -= bytes.length;
      postMessage({ type: 'output', stream, text: decoders[stream].decode(bytes, { stream: true }) });
      if (room <= 0) postMessage({ type: 'output', stream: 'stderr', text: '\nThe rest of the output is not shown.\n' });
    });
    const ms = performance.now() - start;
    used += fino.size();
    postMessage({ type: 'done', status, ms, replace: used > USED_LIMIT });
    next = instance();
    // The next run reports a failure.
    next.catch(() => {});
  } catch (error) {
    // The module is in an unknown state now, so the page starts another worker.
    failed(error);
  }
};
