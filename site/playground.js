// The Run buttons and the playground page. `scripts/site.luau` puts a
// <script class="fino-playground"> behind each sample that runs here and on the
// playground page. Nothing is fetched before the reader presses a button.
(() => {
  'use strict';
  // Fino ends a script after 5 seconds. One that catches that error in a loop
  // goes on, so its worker ends a little later.
  const LIMIT = 8000;
  const settings = document.querySelectorAll('script.fino-playground');
  if (settings.length === 0 || location.pathname.endsWith('/print.html')) return;

  const element = (name, properties = {}, ...children) => {
    const made = Object.assign(document.createElement(name), properties);
    made.append(...children);
    return made;
  };

  // One worker serves the whole page. It exists from the first press of a
  // button until a script has to be ended.
  let worker;
  let ready;
  let active;
  let busy = false;

  function start(directory) {
    if (typeof WebAssembly !== 'object' || typeof Worker !== 'function') {
      return Promise.reject(new Error('This browser does not support WebAssembly, which the playground needs.'));
    }
    if (location.protocol === 'file:') {
      return Promise.reject(new Error('A browser runs samples only on a site, not from a file. Open the documentation at its web address.'));
    }
    return new Promise((resolve, reject) => {
      const failed = (message) => reject(new Error(`The playground did not load. ${message}`));
      worker = new Worker(new URL(`${path_to_root}${directory}/worker.mjs`, location.href), { type: 'module' });
      worker.onerror = (event) => {
        event.preventDefault();
        failed('Check the connection and try again.');
        active?.({ type: 'failed', message: event.message });
      };
      worker.onmessage = ({ data }) => {
        if (data.type === 'ready') resolve();
        else if (active) active(data);
        else failed(data.message);
      };
    });
  }

  function stop() {
    worker?.terminate();
    worker = undefined;
    ready = undefined;
    active = undefined;
  }

  // Runs one request and shows its progress in `view`.
  async function run(directory, view, request) {
    if (busy) {
      if (!view.running) view.status('Another sample is still running.');
      return;
    }
    busy = true;
    view.running = true;
    view.begin();
    try {
      if (!ready) view.status('Loading Fino…');
      ready ??= start(directory);
      let cancelled = false;
      const outcome = await new Promise((resolve, reject) => {
        view.cancel = () => {
          cancelled = true;
          stop();
          resolve('Stopped.');
        };
        ready.then(() => {
          view.loaded();
          if (cancelled) return;
          view.status(request.check ? 'Checking…' : 'Running…');
          const timer = setTimeout(() => {
            stop();
            resolve('Stopped: the script ran for too long.');
          }, LIMIT);
          active = (data) => {
            if (data.type === 'output') {
              view.output(data.stream, data.text);
              return;
            }
            clearTimeout(timer);
            active = undefined;
            if (data.type === 'done') {
              const time = `${Math.max(1, Math.round(data.ms))} ms`;
              if (request.check) resolve(data.status === 0 ? `No problems found (${time}).` : `Problems found (${time}).`);
              else resolve(data.status === 0 ? `Finished in ${time}.` : `Failed with status ${data.status} after ${time}.`);
            } else {
              stop();
              reject(new Error(`The script ended the playground: ${data.message}`));
            }
          };
          const { cancel } = view;
          view.cancel = () => {
            clearTimeout(timer);
            cancel();
          };
          worker.postMessage(request);
        }, reject);
      });
      view.status(outcome);
    } catch (error) {
      stop();
      view.status(error.message);
    } finally {
      busy = false;
      view.running = false;
      view.end();
    }
  }

  // The status line and the output below `buttons`. Screen readers announce
  // the status line, and the output can be scrolled with the keyboard.
  function createView(buttons, directory) {
    const status = element('span', { className: 'fino-status' });
    status.setAttribute('role', 'status');
    const output = element('pre', { className: 'fino-output', tabIndex: 0, hidden: true });
    output.setAttribute('role', 'region');
    output.setAttribute('aria-label', 'Output');
    const cancel = element('button', { type: 'button', textContent: 'Stop', hidden: true });
    // Shown once the reader has the module.
    const licenses = element('a', {
      className: 'fino-licenses',
      href: `${path_to_root}${directory}/THIRD-PARTY-NOTICES.txt`,
      title: 'Licenses of the code in the playground',
      textContent: 'Licenses',
      hidden: true,
    });
    const bar = element('div', { className: 'fino-bar' }, ...buttons, cancel, status, licenses);
    const view = {
      parts: [bar, output],
      running: false,
      cancel() {},
      begin() {
        output.replaceChildren();
        output.hidden = true;
        cancel.hidden = false;
        for (const button of buttons) button.setAttribute('aria-disabled', 'true');
      },
      end() {
        // Keep the focus in the bar when the button that has it goes away.
        if (document.activeElement === cancel) buttons[0].focus();
        cancel.hidden = true;
        for (const button of buttons) button.removeAttribute('aria-disabled');
      },
      loaded() {
        licenses.hidden = false;
      },
      status(text) {
        status.textContent = text;
      },
      output(stream, text) {
        output.hidden = false;
        output.append(stream === 'stderr' ? element('span', { className: 'fino-error', textContent: text }) : text);
      },
    };
    cancel.addEventListener('click', () => view.cancel());
    return view;
  }

  function addToSample(script, sample) {
    const block = script.previousElementSibling;
    const code = block?.matches('pre') ? block.querySelector('code') : undefined;
    if (!code) return;
    const button = element('button', { type: 'button', textContent: 'Run' });
    const view = createView([button], sample.directory);
    button.addEventListener('click', () => {
      run(sample.directory, view, {
        path: sample.path,
        args: sample.args,
        files: sample.files,
        source: sample.before + code.textContent + sample.after,
      });
    });
    script.after(...view.parts);
  }

  function fillPage(place, { directory }) {
    const first = place.querySelector('code').textContent;
    const source = element('textarea', { id: 'fino-source', value: first, rows: 18, spellcheck: false, autocapitalize: 'off' });
    source.setAttribute('autocorrect', 'off');
    source.setAttribute('aria-describedby', 'fino-keys');
    const runButton = element('button', { type: 'button', textContent: 'Run' });
    const checkButton = element('button', { type: 'button', textContent: 'Check' });
    const view = createView([runButton, checkButton], directory);
    const send = (check) => run(directory, view, { path: 'main.luau', args: [], files: {}, source: source.value, check });
    runButton.addEventListener('click', () => send(false));
    checkButton.addEventListener('click', () => send(true));
    source.addEventListener('keydown', (event) => {
      if (event.key === 'Enter' && (event.ctrlKey || event.metaKey)) {
        event.preventDefault();
        send(event.shiftKey);
      }
      // The book turns pages and searches with single keys.
      event.stopPropagation();
    });
    place.replaceChildren(
      element('label', { htmlFor: 'fino-source', textContent: 'Script' }),
      source,
      element('p', { id: 'fino-keys', className: 'fino-keys', textContent: 'Ctrl+Enter runs the script and Ctrl+Shift+Enter checks it. On a Mac, use Command.' }),
      ...view.parts,
      element('p', {}, element('a', {
        href: `${path_to_root}${directory}/THIRD-PARTY-NOTICES.txt`,
        textContent: 'Licenses of the code in the playground',
      })),
    );
  }

  for (const script of settings) {
    const sample = JSON.parse(script.textContent);
    const place = document.getElementById('fino-playground');
    if (sample.path) addToSample(script, sample);
    else if (place) fillPage(place, sample);
  }
})();
