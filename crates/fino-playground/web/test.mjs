import { load } from './fino.mjs';
import createFino from './fino-playground.js';
const t0 = performance.now();
const fino = await load(createFino);
console.log('instantiate ms', (performance.now() - t0).toFixed(1));
const cases = {
  modules: `--!strict
local array = require("@fino/array")
local base64 = require("@fino/base64")
local csv = require("@fino/csv")
local gzip = require("@fino/gzip")
local hash = require("@fino/hash")
local json = require("@fino/json")
local regex = require("@fino/regex")
local time = require("@fino/time")
local toml = require("@fino/toml")
local yaml = require("@fino/yaml")
print(json.encode(array.map(function(n: number) return n * 2 end, {1, 2, 3})))
print(base64.encode("fino"), base64.decode("Zmlubw=="))
print(csv.decode("a,b\\n1,2\\n")[2][2])
print(gzip.decompress(gzip.compress(("x"):rep(1000))) == ("x"):rep(1000))
print(hash.sha256("abc"))
print(time.format_rfc3339(time.parse_rfc3339("2026-12-30T00:00:00Z")))
print(json.encode(toml.decode("[a]\\nb = 1\\n")))
print(json.encode(yaml.decode("a: [1, 2]\\n")))
print(json.encode(regex.find("o+", "foo")))
`,
  integers: `local json = require("@fino/json")
local toml = require("@fino/toml")
local yaml = require("@fino/yaml")
print(json.encode(json.decode("[2147483648, 3000000000, 9007199254740991, -2147483649, 1.5]")))
print(json.encode(toml.decode("a = 3000000000")))
print(json.encode(yaml.decode("a: 3000000000")))
print(json.encode({3000000000, 5}), 2^53)
`,
  context: `--!strict
-- fino: script
local host = require("@fino/host")
local io = require("@fino/io")
local path = require("@fino/path")
local task = require("@fino/task")
local ctx, argv = host.arguments(...)
io.write_line(ctx, path.normalize(ctx, "a/./b/../c"))
task.scope(ctx, function(scope)
    scope.spawn(function() scope.wait(0.02); io.write_line(ctx, "second") end)
    io.write_line(ctx, "first")
end)
io.write_line(ctx, tostring(#argv))
`,
  runtimeError: `local function inner(value)
    return value.missing.field
end

print(pcall(error, "caught"))
inner({})
`,
  syntaxError: 'local x = 1\nlocal = 2\n',
  jsonError: 'local json = require("@fino/json")\njson.decode("{bad")\n',
  noFs: `-- fino: script\nlocal ctx = ...\nrequire("@fino/fs").read(ctx, "a")\n`,
  loop: 'local n = 0\nwhile true do n += 1 end\n',
  recursion: 'local function f() return 1 + f() end\nf()\n',
  memory: 'local t = {}\nwhile true do table.insert(t, ("x"):rep(1e6) .. #t) end\n',
  afterwards: 'print("still alive")\n',
};
for (const [name, source] of Object.entries(cases)) {
  const start = performance.now();
  console.log(`\n== run ${name}`);
  const error = fino.run(source, 1000, (stream, line) => console.log(`${stream}| ${line}`));
  console.log(`error: ${error}\n(${(performance.now() - start).toFixed(1)} ms)`);
}
for (const [name, source] of Object.entries({
  good: cases.modules,
  goodContext: cases.context,
  typeError: '--!strict\nlocal json = require("@fino/json")\nlocal n: number = json.encode({})\n',
  syntax: cases.syntaxError,
  unknownModule: 'require("@fino/nope")\n',
})) {
  const start = performance.now();
  console.log(`\n== check ${name}\n${JSON.stringify(fino.check(source))}\n(${(performance.now() - start).toFixed(1)} ms)`);
}
