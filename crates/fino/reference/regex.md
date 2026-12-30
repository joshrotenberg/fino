Search text with regular expressions.

The module has one function, which finds the first match. It does not return capture groups, find all matches, replace or split.

Patterns use the syntax of the Rust [`regex`](https://docs.rs/regex/1/regex/#syntax) crate:

- Characters: `.`, classes such as `[a-z]` and `[^0-9]`, `\d`, `\w`, `\s` and their opposites `\D`, `\W`, `\S`, and Unicode classes such as `\p{Greek}`.
- Repetition: `*`, `+`, `?`, `{2}`, `{2,}` and `{2,5}`. Each takes as much as it can. Add `?`, as in `.*?`, to take as little as it can.
- Alternatives and groups: `a|b`, `(...)` and `(?:...)`. The first alternative that matches wins, not the longest.
- Positions: `^` and `$` for the start and end of the text, and `\b` for a word boundary.
- Flags: `(?i)` ignores case, `(?m)` lets `^` and `$` match at each line, `(?s)` lets `.` match a line break, and `(?x)` ignores spaces and comments in the pattern.

Look-around such as `(?=...)` and backreferences such as `\1` are not supported and raise an error. Classes and case rules cover all of Unicode, so `\d` also matches digits of other scripts. Use `[0-9]` for ASCII digits. Without `(?m)`, `$` does not match before a line break at the end of the text. With it, `$` matches before `\n` and not before `\r\n`. Use `(?mR)` for text with Windows line endings.

Write a pattern as `[[\d+]]`, because a backslash in a quoted Luau string starts an escape. Use `[=[...]=]` when the pattern contains `]]`.

## find

Returns the first match of `pattern` in `text`, or `nil` when there is none. The match can start anywhere in the text. Put the pattern between `^` and `$` to test the whole text.

A pattern can be up to 4 KiB, and a text up to 1 MiB. Both must be UTF-8. The compiled pattern is limited to 4 MiB for a text up to 256 KiB. For a longer text the limit falls in proportion, down to 1 MiB for a text of 1 MiB. Large counts of Unicode classes reach it: `\w{83}` works on a short text and `\w{84}` raises `Compiled regex exceeds size limit`, and on a text of 1 MiB the largest is `\w{20}`. ASCII classes such as `[A-Za-z0-9_]` allow much larger counts. Groups can nest 250 deep. The pattern is compiled on every call.

Raises when an input passes a limit or is not UTF-8, and when the pattern is not valid. The error for a pattern that is not valid has several lines and points at the problem.

To find plain text, use `string.find(text, word, 1, true)`, which needs no escaping.

```luau
--!strict
local regex = require("@fino/regex")

local line = "2026-06-01 ERROR disk full"
local date = regex.find([[\d{4}-\d{2}-\d{2}]], line)
if date then
    print(date.text, date.start, date.finish)
end
print(regex.find([[(?i)\berror\b]], line) ~= nil)
print(regex.find([[^\d+$]], line))

local ok, message = pcall(regex.find, "[a-z", line)
print(ok, string.find(tostring(message), "unclosed character class", 1, true) ~= nil)
```

```text
2026-06-01	1	10
true
nil
false	true
```

To find every match, search again in the rest of the text. In each new search, `^` and `\b` treat the start of the rest as the start of the text. This loop needs a pattern that cannot match empty text.

```luau
--!strict
local regex = require("@fino/regex")

local rest = "Fixes #12, #40 and #7"
local match = regex.find([[#[0-9]+]], rest)
while match do
    print(match.text)
    rest = string.sub(rest, match.finish + 1)
    match = regex.find([[#[0-9]+]], rest)
end
```

```text
#12
#40
#7
```

## type Match

One match. The table is read-only. `string.sub(text, match.start, match.finish)` gives `match.text`.

- `start`: Position of the first byte of the match, counted from 1. Positions count bytes, not characters, so `é` takes two.
- `finish`: Position of the last byte of the match. For a match of empty text, it is `start - 1`.
- `text`: The matched text.
