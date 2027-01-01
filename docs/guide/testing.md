# Test a project

`fino test` finds files whose names end in `.test.luau` and runs the functions they return.

Every function, option and limit: [`test`](../reference/test.md) in the module reference.

## Write a test

Put the code to test in a module.

<!-- sample: file=slug.luau -->

```luau
--!strict
local function slug(title: string): string
    if title == "" then
        error("the title is empty")
    end
    return (string.gsub(string.lower(title), "[^%w]+", "-"))
end

return slug
```

<!-- sample: file=slug.test.luau -->

```luau
--!strict
local slug = require("./slug")
local test = require("@fino/test")

return {
    ["replaces spaces"] = function()
        test.equal(slug("Green Tea"), "green-tea")
    end,
    ["rejects an empty title"] = function()
        test.throws(function()
            slug("")
        end, "the title is empty")
    end,
}
```

```sh
fino test
```

<!-- sample: output -->

```text
PASS slug.test.luau::rejects an empty title
PASS slug.test.luau::replaces spaces
2 passed, 0 failed, 0 suite errors
```

`test.equal` compares tables by content, so two tables with the same fields are equal. If they differ, the error shows where, for example `.rows[2].name: expected "b" (string), got "c" (string)`.

## Test code that uses files

A test function receives `ctx`, so it can work in a temporary directory.

<!-- sample: file=store.test.luau -->

```luau
--!strict
local fs = require("@fino/fs")
local host = require("@fino/host")
local task = require("@fino/task")
local test = require("@fino/test")

return {
    ["writes the file"] = function(ctx: host.Context)
        task.scope(ctx, function(scope)
            local directory = fs.temp_dir(ctx, scope)
            fs.write(ctx, directory .. "/note.txt", "tea")
            test.equal(fs.read(ctx, directory .. "/note.txt"), "tea")
        end)
    end,
}
```

```sh
fino test store.test.luau
```

<!-- sample: output -->

```text
PASS store.test.luau::writes the file
1 passed, 0 failed, 0 suite errors
```

## Test code that exits

A call of [`process.exit`](errors.md#exit-with-a-status) fails the test that made it, with any status, and the next test runs. To test code that exits, pass it a context with your own `process.exit` function that raises an error.

<!-- sample: file=limit.test.luau -->

```luau
--!strict
local process = require("@fino/process")
local test = require("@fino/test")

local function parse_limit(ctx: process.ExitContext, text: string): number
    return tonumber(text) or process.exit(ctx, 2, "the limit is not a number")
end

local fake: process.ExitContext = {
    process = {
        exit = function(status: number, message: string?): never
            error(`exit {status}: {message}`, 0)
        end,
    },
}

return {
    ["rejects a word"] = function()
        test.equal(parse_limit(fake, "3"), 3)
        test.throws(function()
            parse_limit(fake, "many")
        end, "exit 2: the limit is not a number")
    end,
}
```

```sh
fino test limit.test.luau
```

<!-- sample: output -->

```text
PASS limit.test.luau::rejects a word
1 passed, 0 failed, 0 suite errors
```

## Options, reports and exit status

`fino test` discovers `*.test.luau` files recursively from the nearest project manifest, or from the current directory when no manifest exists. The scan skips symlinks and `.git`. Pass a directory to search there or a `.luau` or `.taro` file to run just that suite. [Tests in Taro](taro.md#test) Relative CLI paths resolve from your current directory. With a manifest, the tests themselves run from the project root. Each test file returns a table of named functions. A function receives the standard CLI context, and it passes if it returns without raising an error. Suites get fresh VMs, and cases within a suite share their VM. [Example suite](../../crates/fino/examples/reference-project/tests/lines.test.luau)

<!-- sample: file=order.test.luau -->

```luau
--!strict
local test = require("@fino/test")

return {
    ["preserves order"] = function()
        test.equal(table.concat({"tea", "coffee"}, ","), "tea,coffee")
    end,
    ["rejects a missing name"] = function()
        test.throws(function() error("name required") end, "name required")
    end,
}
```

`equal(actual, expected)` compares plain tables and buffers by content and every other value with `==`. Key order does not matter, cyclic tables are handled, and long values and paths are shortened. A table with a metatable compares with `==`, so it equals only itself unless the metatable has `__eq`. A field set to `json.null` differs from a missing field. An empty JSON array equals an empty object. Tables used as keys compare by identity, and a table equals itself even when it contains NaN. Use `assert(rawequal(a, b))` to check that two values are the same table or buffer.

`throws` checks that the callback raises and can match literal text in the error. Use `--filter TEXT` to select tests by a case-sensitive substring of `file::name`. The runner executes the top level of each discovered suite to find its cases and reports any suite load errors, even when the filter would skip all of its cases. Results are ordered by file and case name.

`--json` writes a report to stdout on completion, with `passed`, `failed`, `tests`, and `suite_errors`. Each case has a `file`, `name`, and `status`, with an `error` on failure. Test logs from `print` and the standard I/O provider go to stderr. On Unix, stderr also receives native output and inherited subprocess logs. The exit status is `0` when all selected tests pass, `1` for a test or suite failure, and `2` when nothing matches or the command arguments or scan fail. On Unix, Ctrl-C exits with `130` and `SIGTERM` with `143`.

With `fino` on `PATH`, start at the checkout root and run one case from the line-count reference project's `src` directory.

<!-- sample: checkout -->

```sh
(
  cd crates/fino/examples/reference-project/src || exit 1
  fino test --filter 'tests/lines.test.luau::counts the sample' --json
)
```

Fino finds `../fino.toml` and reports the file relative to the project root. The filter spans the `::` separator and matches only `counts the sample file`.

<!-- sample: output -->

```json
{"passed":1,"failed":0,"tests":[{"file":"tests/lines.test.luau","name":"counts the sample file","status":"passed"}],"suite_errors":[]}
```

Change `sample` to `Sample` to try a filter that matches zero cases. Fino exits with status `2` and prints `{"passed":0,"failed":0,"tests":[],"suite_errors":[]}`. With the original filter, omitting `--json` prints a `PASS` line followed by `1 passed, 0 failed, 0 suite errors`.

The full line-count example checks the input in a dependency task and prints the count from a shared Luau module.

<!-- sample: checkout -->

```sh
cd crates/fino/examples/reference-project
fino tasks
fino tasks run report
fino check main.luau
fino check tests/lines.test.luau
fino test --json
```

The report prints `sample.txt: 2 lines`. Now start the watcher.

<!-- sample: same-directory background wait="2 lines" -->

```sh
fino tasks watch report
```

While it is running, change the word `lines` in the output format in `main.luau` to `rows` and save. The task graph runs again and prints `sample.txt: 2 rows`. [Reference project](../../crates/fino/examples/reference-project)

On Unix, use `fino debug --stdio` with a DAP client to launch the same `main.luau`. Set a breakpoint at `src/lines.luau:5`, inspect `breaks`, and continue to the report. [Debugger setup](../debugger-workflow.md#debug-the-project-with-fino)
