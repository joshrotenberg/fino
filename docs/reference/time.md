<!-- Generated from crates/fino/reference/time.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# time

Read the current time and convert between RFC 3339 timestamps and Unix time.

```luau
local time = require("@fino/time")
```

A timestamp is text such as `2024-02-29T12:30:00Z`. Unix time here is a number of milliseconds since 1970-01-01 UTC. The functions do not take a `ctx`.

Luau's own `os` functions cover the rest, and they count in seconds, so multiply or divide by 1000 between the two:

- The current time in whole seconds: `os.time()`.
- A date from its parts: `os.time({year = 2024, month = 2, day = 29, hour = 0})`. It reads the parts as UTC. Without `hour` it uses 12.
- Date arithmetic: `os.time` accepts parts outside their range, so `day = 31 + 30` in January is 1 March in a leap year. For a fixed number of days, add 86400 seconds for each.
- The parts of a time: `os.date("!*t", seconds)` returns a table with `year`, `month`, `day`, `hour`, `min`, `sec`, `yday` and `wday`, where Sunday is 1.
- Other formats: `os.date("!%d %b %Y", seconds)`. The `!` means UTC. Without it the result is in the time zone of the computer.
- Measuring how long something takes: the difference between two calls of `os.clock()`, in seconds. It does not jump when the clock of the computer is set.

`os.time` returns `nil` for dates before 1970. Fino has no named time zones, no parser for other date formats and no type for a duration. To sleep, use `scope.wait` from `@fino/task`.

- [`time.now`](#timenow): Returns the current Unix time in milliseconds, the unit that `format_rfc3339` takes and `parse_rfc3339` returns.
- [`time.parse_rfc3339`](#timeparse_rfc3339): Returns the Unix time of a timestamp in milliseconds.
- [`time.format_rfc3339`](#timeformat_rfc3339): Returns the timestamp for a Unix time in milliseconds.

## time.now

```luau
time.now(): number
```

Returns the current Unix time in milliseconds, the unit that `format_rfc3339` takes and `parse_rfc3339` returns. The result is a whole number, rounded down. Two calls in the same millisecond return the same number.

This is the wall clock of the computer. It can jump forward or back when someone sets it or when it is synchronized, so a later call can return a smaller number. To measure how long something takes, use the difference between two calls of `os.clock()`.

Example:

```luau
--!strict
local time = require("@fino/time")

local now = time.now()
print(now % 1 == 0, time.parse_rfc3339(time.format_rfc3339(now)) == now)

local start = os.clock()
local total = 0
for number = 1, 1000 do
    total += number
end
print(total, os.clock() - start >= 0)
```

Output:

```text
true	true
500500	true
```

## time.parse_rfc3339

```luau
time.parse_rfc3339(timestamp: string): number
```

Returns the Unix time of a timestamp in milliseconds. It needs a date, a `T`, a time with seconds, and `Z` or an offset such as `+02:00`. The two letters can be lowercase. The offset is applied and not kept.

Raises for anything else: a date alone, a space instead of the `T`, a missing offset, a date that does not exist, a leap second, a year outside 0000 to 9999 in UTC, or a fraction with more than three digits.

Example:

```luau
--!strict
local time = require("@fino/time")

local start = time.parse_rfc3339("2024-02-28T23:30:00Z")
local finish = time.parse_rfc3339("2024-02-29T02:00:00.500+01:00")
print(start)
print((finish - start) / 1000 / 60)
print(os.date("!%A", start // 1000))

local ok, message = pcall(time.parse_rfc3339, "2024-02-30T00:00:00Z")
print(ok, message)
```

Output:

```text
1709163000000
90.00833333333334
Wednesday
false	time.parse_rfc3339: day was not in range
```

## time.format_rfc3339

```luau
time.format_rfc3339(unix_millis: number): string
```

Returns the timestamp for a Unix time in milliseconds. The result is always in UTC and ends in `Z`. A fraction appears only when it is not zero, without zeros at its end, so 1500 gives `1970-01-01T00:00:01.5Z`. Because of this the length varies, and sorting the texts does not always sort the times.

Raises when the number is not whole or its year is outside 0000 to 9999. Round a calculated value with `math.floor` first.

Example:

```luau
--!strict
local time = require("@fino/time")

print(time.format_rfc3339(0))
print(time.format_rfc3339(1709163000120))

-- The same time 30 days later.
local day = 24 * 60 * 60 * 1000
print(time.format_rfc3339(time.parse_rfc3339("2024-01-31T09:00:00Z") + 30 * day))

-- The first day of the next month.
local first = os.time({year = 2024, month = 12 + 1, day = 1, hour = 0})
print(time.format_rfc3339(first * 1000))

-- The current time without a fraction.
local now = time.format_rfc3339(time.now() // 1000 * 1000)
print(#now)
```

Output:

```text
1970-01-01T00:00:00Z
2024-02-28T23:30:00.12Z
2024-03-01T09:00:00Z
2025-01-01T00:00:00Z
20
```
