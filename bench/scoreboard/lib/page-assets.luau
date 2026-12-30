--!strict
-- The inline style sheet and the theme switch of index.html.

local STYLE = [[
:root {
  color-scheme: light;
  --page: #f7f7f5; --surface: #ffffff; --surface-2: #f1f1ee; --line: #dededa;
  --text: #191919; --muted: #5f5f5f; --bar: #257de0; --bar-track: #e6e6e2;
  --fino-tint: #eef5fd; --first: #0f4a96; --first-bg: #cce3fd;
  --bad: #b3261e; --warn: #8a5a00; --link: #1757ac;
}
@media (prefers-color-scheme: dark) {
  :root:where(:not([data-theme="light"])) {
    color-scheme: dark;
    --page: #121212; --surface: #191919; --surface-2: #222222; --line: #353535;
    --text: #efefef; --muted: #a3a3a3; --bar: #338ced; --bar-track: #2e2e2e;
    --fino-tint: #16222f; --first: #cce3fd; --first-bg: #0e3d7e;
    --bad: #ff8a80; --warn: #f2c14e; --link: #84b9f3;
  }
}
:root[data-theme="dark"] {
  color-scheme: dark;
  --page: #121212; --surface: #191919; --surface-2: #222222; --line: #353535;
  --text: #efefef; --muted: #a3a3a3; --bar: #338ced; --bar-track: #2e2e2e;
  --fino-tint: #16222f; --first: #cce3fd; --first-bg: #0e3d7e;
  --bad: #ff8a80; --warn: #f2c14e; --link: #84b9f3;
}
* { box-sizing: border-box; }
body { margin: 0; background: var(--page); color: var(--text);
  font: 15px/1.45 system-ui, -apple-system, "Segoe UI", Roboto, sans-serif; }
main { max-width: 1500px; margin: 0 auto; padding: 24px 20px 64px; }
header { display: flex; flex-wrap: wrap; gap: 12px 24px; align-items: flex-start; justify-content: space-between; }
h1 { font-size: 26px; line-height: 1.2; margin: 0 0 6px; }
h2 { font-size: 18px; margin: 40px 0 10px; }
p { margin: 6px 0; max-width: 78ch; }
a { color: var(--link); }
.muted, small { color: var(--muted); }
small { font-size: 12px; }
code { font: 12.5px/1.4 ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; overflow-wrap: anywhere; }
button { font: inherit; color: var(--text); background: var(--surface); border: 1px solid var(--line);
  border-radius: 6px; padding: 6px 12px; cursor: pointer; min-height: 36px; }
button:hover { background: var(--surface-2); }
.banner { border: 1px solid var(--warn); border-left-width: 4px; border-radius: 6px; padding: 10px 14px;
  margin: 16px 0; background: var(--surface); }
.banner.bad { border-color: var(--bad); }
.tiles { display: grid; grid-template-columns: repeat(auto-fit, minmax(150px, 1fr)); gap: 12px; margin: 20px 0 8px; }
.tile { background: var(--surface); border: 1px solid var(--line); border-radius: 8px; padding: 12px 14px; }
.tile b { display: block; font-size: 24px; line-height: 1.2; font-variant-numeric: tabular-nums; }
.scroll { overflow-x: auto; background: var(--surface); border: 1px solid var(--line); border-radius: 8px; }
table { border-collapse: collapse; width: 100%; font-variant-numeric: tabular-nums; }
th, td { padding: 8px 10px; text-align: right; vertical-align: top; border-bottom: 1px solid var(--line); }
td { min-width: 104px; max-width: 132px; }
th:first-child, td:first-child { text-align: left; min-width: 180px; max-width: 220px;
  position: sticky; left: 0; background: var(--surface); z-index: 1; }
th small { font-weight: 400; }
thead th { font-size: 13px; vertical-align: bottom; background: var(--surface); }
thead th small { display: block; }
thead th span { white-space: nowrap; }
tr.group th { text-align: left; background: var(--surface-2); font-size: 13px; padding-top: 12px; }
tr.group th div { position: sticky; left: 10px; display: inline-block; }
tr.group th span { font-weight: 400; color: var(--muted); margin-left: 8px; }
td.fino, th.fino { background: var(--fino-tint); }
td.ref-first, th.ref-first { border-left: 2px solid var(--line); }
td .value { font-weight: 600; font-size: 14px; white-space: nowrap; }
td .place, td .more { display: block; font-size: 12px; color: var(--muted); }
td.first .place { color: var(--first); font-weight: 700; }
td.first .place span { background: var(--first-bg); border-radius: 4px; padding: 0 6px; }
td.problem .value { color: var(--bad); }
td.known .value { color: var(--warn); }
td.quiet .value { color: var(--muted); font-weight: 400; }
td.unranked .value { color: var(--muted); }
td.unranked.fino .value { color: var(--bad); }
td.unranked .bar { visibility: hidden; }
td .more.alert { color: var(--warn); }
.bar { display: block; height: 4px; border-radius: 2px; background: var(--bar-track); margin: 5px 0 3px auto; width: 100%; }
.bar i { display: block; height: 100%; border-radius: 2px; background: var(--bar); }
.noise { display: inline-block; font-size: 12px; color: var(--warn); border: 1px solid currentColor; border-radius: 4px;
  padding: 0 5px; margin-top: 3px; }
details { background: var(--surface); border: 1px solid var(--line); border-radius: 8px; padding: 10px 14px; margin: 10px 0; }
details summary { cursor: pointer; font-weight: 600; }
details .scroll { border: 0; margin-top: 8px; }
table.plain th, table.plain td { text-align: left; font-size: 13px; min-width: 0; max-width: none; position: static; }
table.plain td.num, table.plain th.num { text-align: right; white-space: nowrap; }
ul { padding-left: 20px; margin: 6px 0; }
li { margin: 3px 0; max-width: 90ch; }
@media (max-width: 600px) {
  main { padding: 16px 12px 48px; }
  h1 { font-size: 22px; }
  tr.group th span { display: none; }
  th, td { padding: 7px 9px; }
  th:first-child, td:first-child { min-width: 128px; max-width: 140px; font-size: 13px; }
  table.plain th:first-child, table.plain td:first-child { min-width: 0; max-width: none; }
}
]]

local SCRIPT = [[
(function () {
  var root = document.documentElement, button = document.getElementById("theme");
  function current() {
    return root.dataset.theme || (matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light");
  }
  function label() { button.textContent = current() === "dark" ? "Light theme" : "Dark theme"; }
  button.addEventListener("click", function () { root.dataset.theme = current() === "dark" ? "light" : "dark"; label(); });
  label();
})();
]]

return {STYLE = "\n" .. STYLE, SCRIPT = "\n" .. SCRIPT}
