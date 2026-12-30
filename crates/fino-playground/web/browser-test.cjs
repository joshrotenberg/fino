const http = require('http'), fs = require('fs'), path = require('path'), zlib = require('zlib');
const { chromium } = require('playwright');
const root = path.resolve(process.argv[2]);
const types = { '.html': 'text/html', '.js': 'text/javascript', '.mjs': 'text/javascript', '.wasm': 'application/wasm' };
let bytes = 0;
const cache = {};
const server = http.createServer((req, res) => {
  const file = path.join(root, req.url === '/' ? 'index.html' : path.basename(req.url));
  if (!fs.existsSync(file)) return res.writeHead(404).end();
  const body = cache[file] ??= zlib.gzipSync(fs.readFileSync(file), { level: 9 });
  bytes += body.length;
  res.writeHead(200, { 'content-type': types[path.extname(file)], 'content-encoding': 'gzip' }).end(body);
});
server.listen(0, async () => {
  const browser = await chromium.launch(process.argv[3] ? { executablePath: process.argv[3] } : {});
  const page = await browser.newPage();
  page.on('pageerror', (e) => console.log('pageerror', e.message));
  const status = (re, timeout = 20000) => page.waitForFunction((s) => new RegExp(s).test(document.getElementById('status').textContent), re, { timeout });
  for (let i = 0; i < 3; i++) {
    bytes = 0;
    await page.goto(`http://127.0.0.1:${server.address().port}/`);
    await status('ready');
    console.log(`page to worker ready ${(await page.evaluate(() => window.readyMs)).toFixed(0)} ms, ${bytes} gzip bytes sent`);
  }
  console.log(browser.version());
  const send = async (name, button, source) => {
    await page.fill('#source', source);
    const start = Date.now();
    await page.click(button);
    await status('finished|terminated');
    console.log(`\n== ${name} (${await page.textContent('#status')}, wall ${Date.now() - start} ms)\n${await page.textContent('#output')}`);
  };
  await send('snippet', '#run', 'local json = require("@fino/json")\nlocal csv = require("@fino/csv")\nprint(json.encode(csv.decode("name,n\\nada,1\\n")))\n');
  await send('error with a line number', '#run', 'local config = {}\n\nprint(config.server.port)\n');
  await send('type check', '#check', '--!strict\nlocal json = require("@fino/json")\nlocal n: number = json.encode({})\nprint(n)\n');
  await send('infinite loop', '#run', 'while true do end\n');
  await send('infinite loop that catches the deadline', '#run', 'while true do pcall(function() while true do end end) end\n');
  await status('ready');
  await send('after the worker restart', '#run', 'print("alive")\n');
  await page.screenshot({ path: path.join(root, 'page.png') });
  await browser.close();
  server.close();
});
