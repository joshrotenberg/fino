// Thin wrapper used by the worker and by the Node test.
export async function load(createFino, options = {}) {
  let sink = () => {};
  const module = await createFino({
    ...options,
    print: (line) => sink('stdout', line),
    printErr: (line) => sink('stderr', line),
  });
  const call = (name, source, ...rest) => {
    const text = module.stringToNewUTF8(source);
    let result = 0;
    try {
      result = module[name](text, ...rest);
      return result ? module.UTF8ToString(result) : null;
    } finally {
      module._free(text);
      if (result) module._fino_free(result);
    }
  };
  return {
    run(source, timeoutMs, onLine) {
      sink = onLine;
      return call('_fino_run', source, timeoutMs);
    },
    check: (source) => JSON.parse(call('_fino_check', source)),
  };
}
