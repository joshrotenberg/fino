<!-- Generated from crates/fino/reference/test.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# test

Compare values and expect errors in test files that `fino test` runs.

```luau
local test = require("@fino/test")
```

A test file returns a table of functions. Each key is the name of a test and each value is the test. A test passes when it returns, whatever it returns, and fails when it raises an error. The functions in this module raise when a check fails, and `assert` and `error` work too. A failed check ends its test, and the other tests still run.

File `tests/slug.test.luau`:

```text
--!strict
local test = require("@fino/test")

local function slug(title: string): string
    return (string.gsub(string.lower(title), "%s+", "-"))
end

return {
    ["joins words with dashes"] = function()
        test.equal(slug("Hello big World"), "hello-big-world")
    end,
    ["rejects a number"] = function()
        test.throws(function()
            slug(nil :: any)
        end, "string expected")
    end,
}
```

At a shell prompt you type `fino test`. This script does the same on Linux, where `/proc/self/exe` is the running `fino`:

Example (Linux only, because it starts `/proc/self/exe`, which is the running `fino`):

```luau
--!strict
-- fino: script
local host = require("@fino/host")
local process = require("@fino/process")
local ctx = host.arguments(...)

local result = process.run(ctx, {"/proc/self/exe", "test"})
print(result.stdout)
print(result.status)
```

Output:

```text
PASS tests/slug.test.luau::joins words with dashes
PASS tests/slug.test.luau::rejects a number
2 passed, 0 failed, 0 suite errors

0
```

**Which files run.** The command is `fino test [PATH] [--filter TEXT] [--json]`. Without a path it searches the project, which is the nearest directory with a `fino.toml`, starting at the current directory and going up. Without a `fino.toml` it searches the current directory. The search goes into every subdirectory, including hidden ones, except `.git`, and takes each file whose name ends in `.test.luau`. It does not follow symbolic links. With a directory as `PATH`, it searches there. With a `.luau` file as `PATH`, it runs that file, whatever its name. A relative `PATH` starts at the current directory. Only one path is accepted.

**Which tests run.** `--filter TEXT` runs only the tests whose `FILE::NAME` contains the text, as printed in the results. Upper and lower case differ, and the text is not a pattern. Every file found is still loaded, so its top level runs and its load errors count even when the filter leaves none of its tests.

**How they run.** Files run one after another in the order of their paths, and the tests of a file run in the order of their names, not in the order they are written. Each file gets a fresh Luau state. The tests of one file share its state, so a change to a local at the top of the file is visible to the next test. The working directory is the directory of the `fino.toml`, or the current directory without one. Each test receives one argument, `ctx`, which has the type `host.Context`. There is no setup, teardown, skip or time limit. The results are printed after the last test. While a test hangs, and after Ctrl-C, you see only what the tests themselves printed. For tests that use `@fino/mcp`, run `fino --mcp test`. `fino test` does not check types: run `fino check` on the file for that.

**What a failure looks like.** The result shows `FAIL FILE::NAME` followed by the error and its stack trace. A file that cannot be loaded, or that returns something other than a table of functions with text names that are not blank, gives `ERROR FILE` and counts as a suite error. Other files still run. A file that returns an empty table has no tests and is not an error.

**The exit status** is 0 when every selected test passed, 1 when a test failed or a file could not be loaded, 2 when no test was selected or the options or path are wrong, and on Unix 130 after Ctrl-C.

**`--json`** prints one JSON object instead of the lines above, after the last test. `passed` and `failed` are counts. `tests` has a `file`, `name` and `status` for each test, and an `error` when the status is `"failed"`. `suite_errors` has a `file` and `error` for each file that could not be loaded. What the tests print goes to standard error, so standard output holds only the report. On Windows this covers `print` and the functions in `io`.

- [`test.equal`](#testequal): Raises when `actual` and `expected` differ, and returns nothing when they are equal.
- [`test.throws`](#testthrows): Calls `callback` and raises unless it raises an error.

## test.equal

```luau
test.equal(actual: unknown, expected: unknown): ()
```

Raises when `actual` and `expected` differ, and returns nothing when they are equal. The error points at the line that called `test.equal`.

- Tables are equal when they have the same keys and equal values, at every level. The error names the first difference with its path, as in `.rows[2].name: expected "b" (string), got "c" (string)`. A table with a metatable compares with `==`.
- Buffers are equal when their bytes are.
- Every other value compares with `==`. `1` and `"1"` differ, and `0/0` is not equal to itself.

A field that holds `json.null` differs from a missing field. To check that two values are the same table, use `assert(rawequal(a, b))`.

Example:

```luau
--!strict
local test = require("@fino/test")

local function main()
    local words = string.split("tea,coffee", ",")
    test.equal(words, {"tea", "coffee"})

    local _, message = pcall(function()
        test.equal({size = 2, words = words}, {size = 2, words = {"tea", "milk"}})
    end)
    print(string.match(tostring(message), "%.words.*"))
end

return {main = main}
```

Output:

```text
.words[2]: expected "milk" (string), got "coffee" (string)
```

## test.throws

```luau
test.throws(callback: () -> (), fragment: string?): ()
```

Calls `callback` and raises unless it raises an error. With `fragment`, the text of the error must also contain that text. The comparison is exact: upper and lower case differ, and the text is not a pattern. The error text is `tostring` of what was raised, so it can include the file name and line and, for errors from Fino's own functions, a stack trace. Without `fragment`, any error is accepted, including one from a mistake in the callback.

It returns nothing, so use `pcall` when you need the error itself.

Example:

```luau
--!strict
local test = require("@fino/test")

local function withdraw(balance: number, amount: number): number
    if amount > balance then
        error("not enough money")
    end
    return balance - amount
end

local function main()
    test.throws(function()
        withdraw(10, 20)
    end, "not enough")

    local ok, message = pcall(function()
        test.throws(function()
            withdraw(20, 10)
        end)
    end)
    print(ok, string.match(tostring(message), "expected .*"))
end

return {main = main}
```

Output:

```text
false	expected an error
```
