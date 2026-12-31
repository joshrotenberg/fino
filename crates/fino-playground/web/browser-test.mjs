// Presses the buttons of a built site in Chromium.
// Usage: node browser-test.mjs SITE SITE_JSON [SCREENSHOT_DIRECTORY]
// CHROMIUM names the browser. Without it, Playwright uses the installed Chrome.
import assert from 'node:assert/strict';
import { existsSync, readFileSync, statSync } from 'node:fs';
import { createServer } from 'node:http';
import { createRequire } from 'node:module';
import { extname, join, normalize, resolve } from 'node:path';
import { gzipSync } from 'node:zlib';

const [site, list, pictures] = process.argv.slice(2);
const root = resolve(site);
const { directory, samples } = JSON.parse(readFileSync(list, 'utf8'));
const { chromium } = createRequire(import.meta.url)(process.env.PLAYWRIGHT ?? 'playwright-core');

const types = {
  '.css': 'text/css', '.html': 'text/html', '.js': 'text/javascript', '.mjs': 'text/javascript',
  '.svg': 'image/svg+xml', '.txt': 'text/plain; charset=utf-8', '.wasm': 'application/wasm', '.woff2': 'font/woff2',
};
const packed = new Map();
let requests = [];
const server = createServer((request, response) => {
  const path = normalize(decodeURIComponent(new URL(request.url, 'http://localhost').pathname));
  requests.push(path);
  const file = join(root, path);
  if (!file.startsWith(root) || !existsSync(file) || !statSync(file).isFile()) {
    response.writeHead(404).end();
    return;
  }
  if (!packed.has(file)) packed.set(file, gzipSync(readFileSync(file)));
  response.writeHead(200, {
    'cache-control': 'max-age=600',
    'content-encoding': 'gzip',
    'content-type': types[extname(file)] ?? 'application/octet-stream',
  }).end(packed.get(file));
});
await new Promise((done) => server.listen(0, '127.0.0.1', done));
const base = `http://127.0.0.1:${server.address().port}/`;

const browser = await chromium.launch(
  process.env.CHROMIUM ? { executablePath: process.env.CHROMIUM } : { channel: 'chrome' },
);

async function open(page, name) {
  await page.goto(base + name);
  return page;
}

async function newPage(options = {}) {
  const context = await browser.newContext(options);
  const page = await context.newPage();
  page.on('request', (request) => assert.ok(request.url().startsWith(base), `request to ${request.url()}`));
  page.on('pageerror', (error) => assert.fail(`page error: ${error.message}`));
  return page;
}

const ended = /^(Finished|Failed|Stopped|No problems|Problems|This browser|The playground|The script ended)/;
const settled = async (scope) => {
  const status = scope.locator('.fino-status').first();
  for (let turn = 0; turn < 600; turn += 1) {
    const text = await status.textContent();
    if (ended.test(text)) return text;
    await new Promise((done) => setTimeout(done, 25));
  }
  assert.fail(`still ${await status.textContent()}`);
};

async function press(page, button, source) {
  if (source !== undefined) await page.fill('#fino-source', source);
  await page.click(`#fino-playground button:text-is("${button}")`);
  const status = await settled(page.locator('#fino-playground'));
  return { status, output: await page.locator('#fino-playground .fino-output').textContent() };
}

const checks = {
  async 'loads nothing before the first press, and once after it'() {
    const page = await newPage();
    requests = [];
    await open(page, 'playground.html');
    const served = () => requests.filter((path) => path.startsWith(`/${directory}/`));
    assert.deepEqual(served(), []);
    // Measured inside the page, from the press to the first output.
    const time = () => page.evaluate(() => new Promise((done) => {
      const output = document.querySelector('#fino-playground .fino-output');
      const start = performance.now();
      const observer = new MutationObserver(() => {
        if (!output.textContent) return;
        observer.disconnect();
        done(performance.now() - start);
      });
      observer.observe(output, { childList: true });
      document.querySelector('#fino-playground button').click();
    }));
    const first = await time();
    assert.match(await settled(page.locator('#fino-playground')), /^Finished/);
    assert.equal(await page.locator('.fino-output').textContent(), '{"items":2,"total":16.5}\n');
    assert.equal(served().length, 4, served().join(' '));
    const second = await time();
    await settled(page.locator('#fino-playground'));
    assert.equal(served().length, 4);
    console.log(`  press to output: ${first.toFixed(0)} ms, then ${second.toFixed(0)} ms`);
    for (const path of served()) {
      const file = join(root, path);
      console.log(`  ${path.split('/').pop()}: ${statSync(file).size} bytes, ${packed.get(file).length} with gzip`);
    }
  },

  async 'reports errors and problems'() {
    const page = await open(await newPage(), 'playground.html');
    let { status, output } = await press(page, 'Run', 'local config = {} :: any\n\nprint(config.server.port)\n');
    assert.match(status, /^Failed with status 1/);
    assert.match(output, /main\.luau:3: attempt to index nil with 'port'/);
    ({ status, output } = await press(page, 'Check', '--!strict\nlocal n: number = "one"\nprint(n)\n'));
    assert.match(status, /^Problems found/);
    assert.match(output, /main\.luau:2:19/);
    ({ status, output } = await press(page, 'Check', '--!strict\nprint(1)\n'));
    assert.match(status, /^No problems found/);
    assert.equal(output, '');
    ({ output } = await press(page, 'Run', 'local ctx = ...\nrequire("@fino/http").request(ctx, {url = "http://localhost/"})\n'));
    assert.match(output, /http\.request is not available in the playground/);
    for (const button of ['Run', 'Check']) {
      ({ status, output } = await press(page, button, 'require("@fino/mcp")\n'));
      assert.match(status, button === 'Run' ? /^Failed with status 1/ : /^Problems found/);
      assert.match(output, /@fino\/mcp is not part of this build of Fino/);
    }
  },

  async 'reports a script that is nested too deeply'() {
    const page = await newPage();
    await page.addInitScript(() => {
      globalThis.made = 0;
      globalThis.Worker = class extends Worker {
        constructor(...args) {
          super(...args);
          globalThis.made += 1;
        }
      };
    });
    await open(page, 'playground.html');
    for (const [source, expected] of [
      [`print(${'('.repeat(900)}1${')'.repeat(900)})`, /Code is too complex to typecheck!/],
      [`print(${'{'.repeat(30000)}1${'}'.repeat(30000)})`, /Exceeded allowed recursion depth/],
      [`require('@fino/json')\nprint(${'1 + '.repeat(30000)}1)`, /^The script is nested too deeply for the playground\./],
    ]) {
      const { status, output } = await press(page, 'Check', `--!strict\n${source}\n`);
      assert.match(status, /^Problems found/);
      assert.match(output, expected);
    }
    assert.match((await press(page, 'Check', '--!strict\nprint(1)\n')).status, /^No problems found/);
    // The worker outlives all of them.
    assert.equal(await page.evaluate(() => globalThis.made), 1);
  },

  async 'keeps nothing from one run to the next'() {
    const page = await open(await newPage(), 'playground.html');
    // Every directory that exists at the start, with its entries.
    const list = `local fs = require("@fino/fs")
local ctx = ...
local function visit(path: string)
    for _, entry in fs.list(ctx, path .. "/") do
        local inner = \`{path}/{entry.name}\`
        print(inner)
        if entry.kind == "directory" and entry.name ~= "proc" and entry.name ~= "dev" then visit(inner) end
    end
end
visit("")
`;
    const before = await press(page, 'Run', list);
    assert.match(before.status, /^Finished/);
    assert.match(before.output, /main\.luau/);
    const head = 'local fs = require("@fino/fs")\nlocal ctx = ...\n';
    for (const change of [
      'fs.write(ctx, "a.txt", "a")\nfs.write(ctx, "/kept.txt", "a")\nfs.write(ctx, "../kept.txt", "a")\nfs.mkdir(ctx, "/home/other")\n',
      'fs.rmdir(ctx, "/tmp", {recursive = true})\nfs.write(ctx, "/tmp", "x")\n',
      // More than half of the space, twice.
      'fs.write(ctx, "/large", string.rep("x", 40 * 1024 * 1024))\n',
      'fs.write(ctx, "/large", string.rep("x", 40 * 1024 * 1024))\n',
    ]) {
      const { status, output } = await press(page, 'Run', head + change);
      assert.match(status, /^Finished/, change + output);
      assert.equal((await press(page, 'Run', list)).output, before.output, change);
    }
  },

  async 'starts again after the module cannot be made'() {
    const page = await newPage();
    await page.addInitScript(() => {
      const { postMessage } = Worker.prototype;
      // Refuses the second run as the worker does when it has no instance.
      let runs = 0;
      Worker.prototype.postMessage = function post(message) {
        runs += 1;
        if (runs === 2) this.onmessage({ data: { type: 'failed', message: 'no instance' } });
        else postMessage.call(this, message);
      };
    });
    await open(page, 'playground.html');
    assert.match((await press(page, 'Run', 'print(1)\n')).status, /^Finished/);
    assert.match((await press(page, 'Run', 'print(2)\n')).status, /^The script ended the playground: no instance/);
    assert.equal((await press(page, 'Run', 'print(3)\n')).output, '3\n');
  },

  async 'runs often without running out of memory'() {
    const page = await open(await newPage(), 'playground.html');
    // Each run makes the memory of its instance large.
    const source = 'local t = {}\nfor i = 1, 100 do t[i] = string.rep("x", 1e6) .. i end\nprint(#t)\n';
    for (let turn = 0; turn < 60; turn += 1) {
      const { status, output } = await press(page, 'Run', source);
      assert.match(status, /^Finished/, `run ${turn}: ${output}`);
    }
  },

  async 'replaces the worker after runs that took much memory'() {
    const page = await newPage();
    await page.addInitScript(() => {
      globalThis.made = 0;
      globalThis.live = 0;
      globalThis.Worker = class extends Worker {
        constructor(...args) {
          if (globalThis.refuse) throw new Error('refused');
          super(...args);
          globalThis.made += 1;
          globalThis.live += 1;
        }

        terminate() {
          super.terminate();
          globalThis.live -= 1;
        }
      };
    });
    await open(page, 'playground.html');
    const counts = () => page.evaluate(() => [globalThis.made, globalThis.live]);
    const reach = (made) => page.waitForFunction((count) => globalThis.made === count && globalThis.live === 1, made);
    const large = 'print(#string.rep("x", 150e6))\n';
    const run = async (source, expected) => {
      const { status, output } = await press(page, 'Run', source);
      assert.match(status, /^Finished/, output);
      assert.equal(output, expected);
    };
    await run('print(1)\n', '1\n');
    await run('print(2)\n', '2\n');
    assert.deepEqual(await counts(), [1, 1]);
    await run(large, '150000000\n');
    await reach(2);
    await run('print(3)\n', '3\n');
    assert.deepEqual(await counts(), [2, 1]);

    // Presses Run again at once after a large run, while the next worker loads.
    const follow = async (source) => {
      await page.fill('#fino-source', large);
      const [before, after] = await page.evaluate((next) => new Promise((done) => {
        const status = document.querySelector('#fino-playground .fino-status');
        const button = document.querySelector('#fino-playground button');
        button.click();
        const { made } = globalThis;
        const observer = new MutationObserver(() => {
          if (!status.textContent.startsWith('Finished')) return;
          observer.disconnect();
          setTimeout(() => {
            document.querySelector('#fino-source').value = next;
            button.click();
            done([made, globalThis.made]);
          });
        });
        observer.observe(status, { childList: true, characterData: true, subtree: true });
      }), source);
      assert.equal(after, before + 1);
      assert.equal((await counts())[1], 2);
    };
    await follow('local start = os.clock()\nwhile os.clock() - start < 1 do end\nprint("long")\n');
    assert.match(await settled(page.locator('#fino-playground')), /^Finished/);
    assert.equal(await page.locator('#fino-playground .fino-output').textContent(), 'long\n');
    await reach(3);
    // Stop ends the old worker, and the next one takes over.
    await follow('print("on")\nwhile true do end\n');
    await page.locator('.fino-output:text("on")').waitFor();
    await page.click('#fino-playground button:text-is("Stop")');
    assert.equal(await settled(page.locator('#fino-playground')), 'Stopped.');
    await run('print(4)\n', '4\n');
    await reach(4);
    for (let turn = 0; turn < 10; turn += 1) {
      await run(large, '150000000\n');
      assert.ok((await counts())[1] <= 2);
    }
    await page.waitForFunction(() => globalThis.live === 1);

    // Without a next worker, the page keeps the one it has.
    const [made] = await counts();
    await page.evaluate(() => { globalThis.refuse = true; });
    await run(large, '150000000\n');
    await run('print(5)\n', '5\n');
    assert.deepEqual(await counts(), [made, 1]);
    await page.evaluate(() => { globalThis.refuse = false; });
    await run('print(6)\n', '6\n');
    await reach(made + 1);
  },

  async 'ends scripts that do not end'() {
    const page = await open(await newPage(), 'playground.html');
    let { status, output } = await press(page, 'Run', 'while true do end\n');
    assert.match(status, /^Failed with status 1 after 5\d\d\d ms/);
    assert.match(output, /deadline exceeded/);
    ({ status } = await press(page, 'Run', 'while true do pcall(function() while true do end end) end\n'));
    assert.equal(status, 'Stopped: the script ran for too long.');
    ({ status } = await press(page, 'Run', 'print("alive")\n'));
    assert.match(status, /^Finished/);
    await page.fill('#fino-source', 'print("on")\nwhile true do end\n');
    await page.click('#fino-playground button:text-is("Run")');
    await page.locator('.fino-output:text("on")').waitFor();
    await page.click('#fino-playground button:text-is("Stop")');
    assert.equal(await settled(page.locator('#fino-playground')), 'Stopped.');
    ({ output } = await press(page, 'Run', 'for _ = 1, 1e6 do print(("x"):rep(100)) end\n'));
    assert.match(output, /The rest of the output is not shown\.\n$/);
    assert.ok(output.length < 1.2e6);
  },

  async 'works from the keyboard'() {
    const page = await open(await newPage(), 'playground.html');
    await page.focus('#fino-source');
    await page.keyboard.press('ArrowRight');
    await page.keyboard.press('s');
    assert.ok(page.url().endsWith('/playground.html'));
    await page.fill('#fino-source', 'print("typed")\n');
    await page.keyboard.press('Control+Enter');
    assert.match(await settled(page.locator('#fino-playground')), /^Finished/);
    await page.keyboard.press('Tab');
    await page.keyboard.press('Tab');
    assert.equal(await page.evaluate(() => document.activeElement.textContent), 'Check');
    await page.keyboard.press('Enter');
    assert.match(await settled(page.locator('#fino-playground')), /^No problems/);
  },

  async 'links to the licenses of the module'() {
    const page = await open(await newPage(), 'playground.html');
    await page.click('a:text-is("Licenses of the code in the playground")');
    assert.equal(page.url(), `${base}${directory}/THIRD-PARTY-NOTICES.txt`);
    assert.match(await page.textContent('body'), /^THIRD-PARTY NOTICES\n/);
    // The page has no second, shorter link beside the status.
    await open(page, 'playground.html');
    await press(page, 'Run');
    assert.equal(await page.locator('a:text("Licenses")').count(), 1);
    // On the other pages the link comes with the module.
    await open(page, 'reference/csv.html');
    const bar = page.locator('main .fino-bar').first();
    const link = bar.locator('a:text-is("Licenses")');
    assert.equal(await link.isVisible(), false);
    await bar.locator('button').first().click();
    await settled(bar);
    assert.ok(await link.isVisible());
    await link.click();
    assert.equal(page.url(), `${base}${directory}/THIRD-PARTY-NOTICES.txt`);
  },

  async 'says so when WebAssembly is missing'() {
    const page = await newPage();
    await page.addInitScript(() => delete globalThis.WebAssembly);
    await open(page, 'playground.html');
    const { status } = await press(page, 'Run');
    assert.match(status, /^This browser does not support WebAssembly/);
  },

  async 'runs every listed sample'() {
    const page = await newPage();
    const pages = new Map();
    for (const sample of samples) pages.set(sample.page, [...(pages.get(sample.page) ?? []), sample]);
    let count = 0;
    const different = [];
    for (const [name, expected] of pages) {
      await open(page, name.replace(/README\.md$/, 'index.md').replace(/\.md$/, '.html'));
      const bars = page.locator('main .fino-bar');
      assert.equal(await bars.count(), expected.length, name);
      for (let index = 0; index < expected.length; index += 1) {
        const bar = bars.nth(index);
        await bar.locator('button').first().click();
        const status = await settled(bar);
        const place = `${name}:${expected[index].line}`;
        const { result } = expected[index];
        assert.match(status, result.status === 0 ? /^Finished in/ : new RegExp(`^Failed with status ${result.status} `), place);
        const output = page.locator('main .fino-output').nth(index);
        const errors = (await output.locator('.fino-error').allTextContents()).join('');
        const text = await output.evaluate((shown) =>
          [...shown.childNodes].filter((node) => node.nodeType === Node.TEXT_NODE).map((node) => node.data).join(''));
        if (text !== result.stdout || errors !== result.stderr) different.push({ place, text, errors, result });
        count += 1;
      }
    }
    assert.deepEqual(different, []);
    console.log(`  ${count} samples on ${pages.size} pages`);
  },
};

let failed = 0;
for (const [name, check] of Object.entries(checks)) {
  try {
    await check();
    console.log(`ok ${name}`);
  } catch (error) {
    failed += 1;
    console.log(`FAILED ${name}\n${error.stack}`);
  }
}

if (pictures) {
  for (const colorScheme of ['light', 'dark']) {
    const page = await newPage({ colorScheme, deviceScaleFactor: 2, viewport: { width: 1200, height: 900 } });
    await open(page, 'playground.html');
    await press(page, 'Run');
    await page.screenshot({ path: join(pictures, `page-${colorScheme}.png`) });
    await open(page, 'reference/csv.html');
    const bar = page.locator('main .fino-bar').first();
    await bar.locator('button').first().click();
    await settled(bar);
    await page.locator('main .fino-output').first().scrollIntoViewIfNeeded();
    await page.screenshot({ path: join(pictures, `sample-${colorScheme}.png`) });
  }
}
await browser.close();
server.close();
process.exitCode = failed === 0 ? 0 : 1;
