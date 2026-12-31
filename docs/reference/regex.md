<!-- Generated from crates/fino/reference/regex.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# regex

Search and replace text with regular expressions.

```luau
local regex = require("@fino/regex")
```

`find` returns the first match, `find_all` returns every match, and `replace_all` replaces every match. A match holds the text of its capture groups, by number and by name.

Patterns use the syntax of the Rust [`regex`](https://docs.rs/regex/1/regex/#syntax) crate:

- Characters: `.`, classes such as `[a-z]` and `[^0-9]`, `\d`, `\w`, `\s` and their opposites `\D`, `\W`, `\S`, and Unicode classes such as `\p{Greek}`.
- Repetition: `*`, `+`, `?`, `{2}`, `{2,}` and `{2,5}`. Each takes as much as it can. Add `?`, as in `.*?`, to take as little as it can.
- Alternatives: `a|b`. The first alternative that matches wins, not the longest.
- Groups: `(...)` captures the text it matches, `(?<name>...)` also gives the group a name, and `(?:...)` only groups. Groups are numbered from 1 by their opening parentheses.
- Positions: `^` and `$` for the start and end of the text, and `\b` for a word boundary.
- Flags: `(?i)` ignores case, `(?m)` lets `^` and `$` match at each line, `(?s)` lets `.` match a line break, and `(?x)` ignores spaces and comments in the pattern.

Look-around such as `(?=...)` and backreferences such as `\1` are not supported and raise an error. Classes and case rules cover all of Unicode, so `\d` also matches digits of other scripts. Use `[0-9]` for ASCII digits. Without `(?m)`, `$` does not match before a line break at the end of the text. With it, `$` matches before `\n` and not before `\r\n`. Use `(?mR)` for text with Windows line endings.

Write a pattern as `[[\d+]]`, because a backslash in a quoted Luau string starts an escape. Use `[=[...]=]` when the pattern contains `]]`.

- [`regex.find`](#regexfind): Returns the first match of `pattern` in `text`, or `nil` when there is none.
- [`regex.find_all`](#regexfind_all): Returns every match of `pattern` in `text`, from left to right, as a list.
- [`regex.replace_all`](#regexreplace_all): Returns `text` with every match of `pattern` replaced.
- Types: [`Match`](#type-match), [`Groups`](#type-groups)

## regex.find

```luau
regex.find(pattern: string, text: string): Match?
```

Returns the first match of `pattern` in `text`, or `nil` when there is none. The match can start anywhere in the text. Put the pattern between `^` and `$` to test the whole text.

A pattern can be up to 4 KiB, and a text up to 1 MiB. Both must be UTF-8. The compiled pattern is limited to 4 MiB for a text up to 256 KiB. For a longer text the limit falls in proportion, down to 1 MiB for a text of 1 MiB. Large counts of Unicode classes reach it: `\w{83}` works on a short text and `\w{84}` raises `Compiled regex exceeds size limit`, and on a text of 1 MiB the largest is `\w{20}`. ASCII classes such as `[A-Za-z0-9_]` allow much larger counts. Groups can nest 250 deep, and a pattern can capture up to 100 groups. The match and the text of its groups can take up to 16 MiB together. Nested groups can reach that, because each one repeats the text inside it. The pattern is compiled on every call.

Groups can make a search much slower. On 1 MiB of text, the regular expression engine alone took, in an optimized build, about 10 milliseconds for `(a+)` and 18 seconds for `^([a-z]{1,900})+$`, which takes 50 milliseconds with `(?:...)`. Write `(?:...)` for a group that you do not read. A deadline or Ctrl-C cannot stop a single search. It takes effect when the search ends, and in `find_all` and `replace_all` between two matches.

Raises when an input passes a limit or is not UTF-8, and when the pattern is not valid. The error for a pattern that is not valid has several lines and points at the problem.

To find plain text, use `string.find(text, word, 1, true)`, which needs no escaping.

Example:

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

Output:

```text
2026-06-01	1	10
true
nil
false	true
```

Parentheses capture parts of the match. Read a group from `groups` by number or name. A group that did not take part in the match is `nil`, so strict mode asks for a check or a default.

Example:

```luau
--!strict
local regex = require("@fino/regex")

local ADDRESS = [[(?<host>[a-z.]+)(:(?<port>[0-9]+))?]]
for _, text in {"localhost:8080", "example.com"} do
    local match = assert(regex.find(ADDRESS, text))
    print(match.groups.host, match.groups[1], match.groups.port or "no port")
end
```

Output:

```text
localhost	localhost	8080
example.com	example.com	no port
```

## regex.find_all

```luau
regex.find_all(pattern: string, text: string): {Match}
```

Returns every match of `pattern` in `text`, from left to right, as a list. The list is empty when there is no match. Each item is the same kind of table that `find` returns, and its positions count from the start of the whole text.

Matches do not overlap: each search starts where the last match ended. A pattern that can match empty text also gives empty matches, but none directly after another match.

The limits and errors of `find` apply. A result can have up to 500,000 matches and captured groups together, with up to 16 MiB of text. A larger one raises.

Example:

```luau
--!strict
local regex = require("@fino/regex")

for _, match in regex.find_all([[#([0-9]+)]], "Fixes #12, #40 and #7") do
    print(match.text, match.groups[1], match.start)
end

local settings: {[string]: string} = {}
for _, match in regex.find_all([[(?<key>\w+)=(?<value>\S*)]], "mode=fast depth=3") do
    settings[match.groups.key or ""] = match.groups.value
end
print(settings.mode, settings.depth)
print(#regex.find_all("z", "Fixes #12"))
```

Output:

```text
#12	12	7
#40	40	12
#7	7	20
fast	3
0
```

## regex.replace_all

```luau
regex.replace_all(
    pattern: string,
    text: string,
    replacement: string | ((match: Match) -> string),
): string
```

Returns `text` with every match of `pattern` replaced. Text without a match is returned as it is.

With a string as `replacement`, `$1` and `${1}` stand for the text of group 1, `${name}` for a named group and `$0` for the whole match. Write `$$` for a dollar sign. All digits after `$` belong to the number, so write `${1}0` to put a zero after group 1. A group that did not take part in the match gives empty text. In a Luau string between backticks, `{` starts an expression, so use another kind of quotes for a replacement with `${name}`.

With a function as `replacement`, the function receives each match and returns the text for it. The text it returns is used as it is, and `$` has no meaning in it. An error in the function ends the call. To replace only some matches, return `match.text` for the others.

The limits and errors of `find` apply. The replacement string can be up to 1 MiB and the result up to 16 MiB. With a function, the limits of `find_all` apply too. Raises when the replacement string refers to a group that the pattern does not have, or has a `$` that is not one of the forms above. Raises when the function returns anything but a string.

Example:

```luau
--!strict
local regex = require("@fino/regex")

local DATE = [[(?<year>\d{4})-(?<month>\d{2})-(?<day>\d{2})]]
print(regex.replace_all(DATE, "due 2026-12-30", "${day}.${month}.${year}"))
print(regex.replace_all([[(\w+)@(\w+)]], "ada@home, bob@work", "$2:$1"))
print(regex.replace_all([[\d+]], "tea 3, cake 5", "$$$0"))

print(regex.replace_all([=[\b[a-z]]=], "green tea", function(match)
    return string.upper(match.text)
end))

local ok, message = pcall(regex.replace_all, [[(\d+)]], "10", "$2")
print(ok, message)
```

Output:

```text
due 30.12.2026
home:ada, work:bob
tea $3, cake $5
Green Tea
false	regex.replace_all: the pattern has no group "2" for the replacement
```

## Types

### type Match

One match. The table is read-only. `string.sub(text, match.start, match.finish)` gives `match.text`.

`json.encode` raises for a match whose `groups` it cannot write. See [Groups](#type-groups).

Type name in a script: `regex.Match`.

- `read start: number`: Position of the first byte of the match, counted from 1. Positions count bytes, not characters, so `é` takes two.
- `read finish: number`: Position of the last byte of the match. For a match of empty text, it is `start - 1`.
- `read text: string`: The matched text.
- `read groups: Groups`: The text of the capture groups.

### type Groups

```luau
type Groups = {read [number | string]: string?}
```

The text of the groups of one match. The table is read-only. Index it with the number of a group or with its name. A named group has a number too. The value is `nil` for a group that did not take part in the match and for one that the pattern does not have. `#` does not count groups reliably, because such a group leaves a gap.

`json.encode` of this table, or of a match that holds it, raises when a named group took part in the match, or when a group took part and one before it did not. Names and numbers cannot be mixed in JSON, and a list cannot have a gap. A pattern with an optional group can therefore encode for one text and raise for another. A group that matched empty text took part. It also raises when the result passes 16 MiB of JSON. Encode `match.text`, or a table of the groups that you want, such as `{year = match.groups.year}`.

Type name in a script: `regex.Groups`.
