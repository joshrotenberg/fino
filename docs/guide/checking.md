# Check a script

`fino check FILE` reads a script and the modules it loads, and reports mistakes without running anything. It follows every `require` with a literal path. It ships inside `fino`, so there is nothing to install.

## Find a mistake before the script runs

<!-- sample: file=total.luau check=1 -->

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local host = require("@fino/host")
local ctx = host.arguments(...)

local lines = fs.read_line(ctx, "prices.txt")
print(#lines)
```

<!-- sample: fails=1 -->

```sh
fino check total.luau
```

The function is called `read_lines`, so the checker rejects the script. The report gives the file, line and column. The message continues with a list of the keys that exist, left out here.

<!-- sample: stderr -->

```text
total.luau:7:15: TypeError: Key 'read_line' not found in table ...
local lines = fs.read_line(ctx, "prices.txt")
              ^
```

The exit status is 1 for an error and 0 otherwise. A warning, for example about a variable that is never used, is printed and leaves the status at 0. Put an underscore in front of a name you do not use on purpose, as in `_ctx`.

## Choose how strict the check is

Start every script with `--!strict`. Then the checker infers types everywhere and reports each use that does not fit. Without the line it reports less. `--!nocheck` turns the check off for a file.

`fino FILE` does not run the checker. A script with a type error still starts, and fails only when it reaches the mistake. Run `fino check` first, for example in CI.

`fino check` takes one file. To check several, loop over them and remember a failure. Without `status`, the loop would report only the result of the last file. Save this as `check-all.sh`.

<!-- sample: file=check-all.sh -->

```sh
status=0
for script in *.luau; do
    fino check "$script" || status=1
done
exit "$status"
```

The directory has the faulty `total.luau` and a correct script that is checked after it.

<!-- sample: fails=1 -->

```sh
printf -- '--!strict\nprint("ok")\n' > zebra.luau
sh check-all.sh
```

<!-- sample: stderr -->

```text
total.luau:7:15: TypeError: Key 'read_line' not found in table ...
```

## Say what a value is

Two forms help the checker with data from outside.

```luau
--!strict
local json = require("@fino/json")

-- `::` states a type. The checker believes it and nothing tests it.
local point = json.decode('{"x": 1, "y": 2}') :: {x: number, y: number}
print(point.x + point.y)

-- A test with `type` or `assert` works at run time, and the checker follows it.
local value: unknown = json.decode("5")
if type(value) == "number" then
    print(value + 1)
end
```

<!-- sample: output -->

```text
3
6
```

## Checker and editor

[Check diagnostics](../check-diagnostics.md) describes the JSON report for editors and CI. [Editor definitions](../editor-definitions.md) sets up completion. A file that loads `@fino/mcp` needs `fino --mcp check FILE`.

## Limits

- The strict checker can accept unknown keys in inline filesystem option tables. The disk provider rejects them at runtime before changing any files or directories. [Filesystem options](../filesystem-operations.md#option-tables)
- The runner embeds Luau 0.748 and its analyzer. [Analyzer contract](../runtime-plan.md#runtime-contracts)
