// Loads the module and runs one file at a time. `worker.mjs` uses it in the
// browser and `cli.mjs` in Node.

const MEBIBYTE = 1024 * 1024;
const NO_SPACE = 51; // ENOSPC in Emscripten's numbering

// Keeps the files of a script below `bytes` and `nodes`. Emscripten holds them
// outside the module's memory, so its memory limit does not cover them. Returns
// a function that gives the bytes they take.
function limitFiles(FS, { bytes, nodes }) {
  FS.writeFile('/.probe', '');
  const file = FS.lookupPath('/.probe').node.stream_ops;
  const directory = FS.root.node_ops;
  FS.unlink('/.probe');
  let written = 0;
  let made = 0;
  const count = () => {
    written = 0;
    made = 0;
    const visit = (node) => {
      made += 1;
      if (FS.isDir(node.mode)) Object.values(node.contents).forEach(visit);
      else written += node.usedBytes ?? 0;
    };
    visit(FS.root);
  };
  // Removed files are only noticed when a limit is reached and all are counted.
  const reserve = (size, entries) => {
    if (written + size > bytes || made + entries > nodes) {
      count();
      if (written + size > bytes || made + entries > nodes) throw new FS.ErrnoError(NO_SPACE);
    }
    written += size;
    made += entries;
  };
  const { write } = file;
  file.write = (stream, buffer, offset, length, position, canOwn) => {
    reserve(Math.max(0, position + length - stream.node.usedBytes), 0);
    return write(stream, buffer, offset, length, position, canOwn);
  };
  for (const name of ['mknod', 'symlink']) {
    const make = directory[name];
    directory[name] = (...args) => {
      reserve(0, 1);
      return make(...args);
    };
  }
  return () => {
    count();
    return written;
  };
}

/// `createFino` is the default export of the generated `fino-playground.js`.
export async function load(createFino, options = {}) {
  let output = () => {};
  let input = new Uint8Array();
  let read = 0;
  const pending = { stdout: [], stderr: [] };
  let posts = 0;
  let last = 0;
  const flush = (stream) => {
    if (pending[stream].length === 0) return;
    const bytes = Uint8Array.from(pending[stream]);
    pending[stream] = [];
    posts += 1;
    last = performance.now();
    output(stream, bytes);
  };
  // A line is passed on at once, unless there are many of them.
  const write = (stream) => (byte) => {
    if (byte === null) return;
    const bytes = pending[stream];
    bytes.push(byte & 255);
    const line = byte === 10 && (posts < 200 || performance.now() - last > 50);
    if (line || bytes.length >= 32768) flush(stream);
  };
  const module = await createFino({
    ...options,
    stdin: () => (read < input.length ? input[read++] : null),
    stdout: write('stdout'),
    stderr: write('stderr'),
  });
  const { FS } = module;
  const fileBytes = limitFiles(FS, { bytes: 64 * MEBIBYTE, nodes: 20000 });

  return {
    FS,
    fileBytes,
    /// Runs `path` and returns its exit status. `timeout` is in seconds.
    /// With `check` it is type-checked instead.
    run({ path, args = [], env = {}, stdin = new Uint8Array(), timeout, check = false }, onOutput) {
      output = onOutput;
      input = stdin;
      read = 0;
      posts = 0;
      last = 0;
      const request = module.stringToNewUTF8(JSON.stringify({ path, args, env, timeout, check }));
      try {
        return module._fino_run(request);
      } catch (error) {
        // Browsers give a worker less stack than a program has. Each run has its
        // own instance, so nothing else is lost.
        if (!/call stack|recursion/i.test(error?.message)) throw error;
        flush('stdout');
        flush('stderr');
        onOutput('stderr', new TextEncoder().encode('The script is nested too deeply for the playground. Install Fino to run or check it.\n'));
        return 1;
      } finally {
        flush('stdout');
        flush('stderr');
        module._free(request);
      }
    },
  };
}

/// Writes `files`, a table from path to text or bytes, below `directory`. A
/// path that ends with `/` is a directory.
export function place(FS, directory, files) {
  for (const [name, content] of Object.entries(files)) {
    const path = `${directory}/${name}`;
    if (name.endsWith('/')) {
      FS.mkdirTree(path.slice(0, -1));
    } else {
      FS.mkdirTree(path.slice(0, path.lastIndexOf('/')));
      FS.writeFile(path, content);
    }
  }
}
