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

The function is called `read_lines`, so the checker rejects the script. The report gives the file, line and column, and the closest name.

<!-- sample: stderr -->

```text
total.luau:7:15: TypeError: Module '@fino/fs' has no 'read_line'. Did you mean 'read_lines'?
local lines = fs.read_line(ctx, "prices.txt")
              ^
```

The exit status is 1 for an error and 0 otherwise. A warning, for example about a variable that is never used, is printed and leaves the status at 0. Put an underscore in front of a name you do not use on purpose, as in `_ctx`.

## Choose how strict the check is

Start every script with `--!strict`. Then the checker infers types everywhere and reports each use that does not fit. `--!nocheck` turns the check off for a file.

Without either line the checker still reports an unknown global name and an [unknown option](#find-a-wrong-option). It can miss a misspelled function of a module, such as `fs.read_line` above, a missing argument, a value of the wrong type and a field that a table does not have. This file leaves out the second argument.

<!-- sample: file=order.luau -->

```luau
local function total(cents: number, count: number): number
    return cents * count
end

print(total(450))
```

The check passes, and the script then fails.

```sh
fino check order.luau
```

<!-- sample: fails=1 -->

```sh
fino order.luau
```

<!-- sample: stderr -->

```text
runtime error: /home/ada/demo/order.luau:2: attempt to perform arithmetic (mul) on number and nil
...
```

With `--!strict` on the first line, the checker finds the mistake.

```sh
mkdir strict
printf -- '--!strict\n' | cat - order.luau > strict/order.luau
```

<!-- sample: fails=1 -->

```sh
fino check strict/order.luau
```

<!-- sample: stderr -->

```text
strict/order.luau:6:7: TypeError: Argument count mismatch. Function expects 2 arguments, but only 1 is specified
...
```

`fino FILE` does not run the checker. A script with a type error still starts, and fails only when it reaches the mistake. Run `fino check` first, for example in CI.

## Check several files in CI

`fino check` takes one file. To check several, loop over them and remember a failure. Without `status`, the loop would report only the result of the last file. Save this as `check-all.sh`.

<!-- sample: file=check-all.sh -->

```sh
status=0
for script in *.luau; do
    fino check "$script" || status=1
done
exit "$status"
```

Add a correct script that is checked after the faulty `total.luau`. The result is still a failure.

```sh
printf -- '--!strict\nprint("ok")\n' > zebra.luau
```

<!-- sample: fails=1 -->

```sh
sh check-all.sh
```

<!-- sample: stderr -->

```text
total.luau:7:15: TypeError: Module '@fino/fs' has no 'read_line'. Did you mean 'read_lines'?
...
```

## Find a wrong option

A wrong option in a call is an error too. `process.run` takes its time limit as `timeout`, in seconds.

<!-- sample: file=pause.luau check=1 -->

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local ctx = host.arguments(...)

process.run(ctx, {"sleep", "1"}, {timeout_ms = 1000})
```

<!-- sample: fails=1 -->

```sh
fino check pause.luau
```

<!-- sample: stderr -->

```text
pause.luau:7:35: TypeError: Unknown option 'timeout_ms'. Did you mean 'timeout'? Accepted options: cwd, env, input, max_output, stderr, stdout, timeout
...
```

The checker sees the options only where it knows the type of the table, such as in the call. If you build the table in a variable first, declare its type: `local options: process.RunOptions = {timeout = 1}`. Most modules also reject an unknown option when the script runs. `tcp.connect` ignores it. With `{ssl = true}` in place of `{tls = true}`, `tcp.connect` connects without encryption. [Checked options](../check-diagnostics.md#option-keys-and-module-functions)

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

The runner embeds Luau 0.748 and its analyzer. [Analyzer contract](../runtime-plan.md#runtime-contracts)
