// Runs scripts away from the page, so that the page can end one that hangs.
import createFino from './fino-playground.js';
import { clear, load, place } from './fino.mjs';

const HOME = '/home/ada/demo';
const OUTPUT_LIMIT = 1024 * 1024;
const TIMEOUT = 5;

const ready = load(createFino);
ready.then(
  (fino) => {
    fino.FS.mkdirTree(HOME);
    postMessage({ type: 'ready' });
  },
  (error) => postMessage({ type: 'failed', message: String(error?.message ?? error) }),
);

onmessage = async ({ data }) => {
  const fino = await ready;
  clear(fino.FS, HOME);
  clear(fino.FS, '/tmp');
  place(fino.FS, HOME, { ...data.files, [data.path]: data.source });
  fino.FS.chdir(HOME);
  const decoders = { stdout: new TextDecoder(), stderr: new TextDecoder() };
  let room = OUTPUT_LIMIT;
  const start = performance.now();
  try {
    const status = fino.run({ ...data, timeout: TIMEOUT, env: { HOME, PATH: '/usr/bin:/bin' } }, (stream, bytes) => {
      if (room <= 0) return;
      room -= bytes.length;
      postMessage({ type: 'output', stream, text: decoders[stream].decode(bytes, { stream: true }) });
      if (room <= 0) postMessage({ type: 'output', stream: 'stderr', text: '\nThe rest of the output is not shown.\n' });
    });
    postMessage({ type: 'done', status, ms: performance.now() - start });
  } catch (error) {
    // The module is in an unknown state now, so the page starts another worker.
    postMessage({ type: 'failed', message: String(error?.message ?? error) });
  }
};
