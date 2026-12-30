import createFino from './fino-playground.js';
import { load } from './fino.mjs';
const ready = load(createFino);
ready.then(() => postMessage({ type: 'ready' }));
onmessage = async ({ data }) => {
  const fino = await ready;
  const start = performance.now();
  try {
    if (data.type === 'check') postMessage({ type: 'check', report: fino.check(data.source), ms: performance.now() - start });
    else {
      const error = fino.run(data.source, data.timeout ?? 2000, (stream, line) => postMessage({ type: 'line', stream, line }));
      postMessage({ type: 'done', error, ms: performance.now() - start });
    }
  } catch (error) {
    postMessage({ type: 'crash', error: String(error?.stack ?? error) });
  }
};
