# Text, time and bytes

Luau's own `string` functions cover most text work: `string.split`, `string.find`, `string.gsub` with [Lua patterns](https://luau.org/library#string-library), `string.format`. The modules on this page add regular expressions, timestamps, Base64, gzip and checksums. They take strings and need no `ctx`.

Every function, option and limit: [`regex`](../reference/regex.md), [`time`](../reference/time.md), [`base64`](../reference/base64.md), [`gzip`](../reference/gzip.md) and [`hash`](../reference/hash.md) in the module reference.

## Search with a regular expression

`regex.find` returns the first match, or `nil` when there is none. `regex.find_all` returns every match.

```luau
--!strict
local regex = require("@fino/regex")

local match = regex.find([[\d{4}-\d{2}-\d{2}]], "released on 2026-12-30")
if match ~= nil then
    print(match.text, match.start, match.finish)
end
print(regex.find("(?i)TEA", "green tea") ~= nil, regex.find("x+", "green tea"))

local LINE = [[(?<level>[A-Z]+): (?<message>.+)]]
for _, found in regex.find_all(LINE, "WARN: disk is full\nERROR: no answer") do
    print(found.groups.level, found.groups[2])
end
```

<!-- sample: output -->

```text
2026-12-30	13	22
true	nil
WARN	disk is full
ERROR	no answer
```

A match is a read-only record with `text`, `start`, `finish` and `groups` fields. The positions are one-based UTF-8 byte indices, both inclusive, so `string.sub(text, match.start, match.finish)` returns the matched text. For an empty match, `finish == start - 1`. `groups` holds the text of each `(...)` in the pattern by number, and of each `(?<name>...)` by name as well. A group that did not take part in the match is `nil`. [Strict example](../../crates/fino/examples/runtime-compat/fino-regex.luau) · [CLI and embedding tests](../../crates/fino/tests/regex.rs)

Each call compiles a Rust regex and searches one UTF-8 string. Unicode classes, alternation and inline flags are supported. Backreferences, look-around and malformed syntax raise errors. Limits are 4 KiB of pattern text and 1 MiB of input text. The approximate compiled-size limit is 4 MiB for inputs through 256 KiB, then decreases inversely with the input length to 1 MiB at maximum input size. Fino checks for interruption around compilation and after each match. [Pattern syntax](https://docs.rs/regex/1.13.2/regex/#syntax) · [Pinned runtime comparison](../runtime-compatibility.md#regular-expression-matching)

## Replace with a regular expression

`regex.replace_all` replaces every match. In the replacement, `$1` stands for the first group and `${name}` for a named one. Write `$$` for a dollar sign. Pass a function to compute the new text from each match.

```luau
--!strict
local regex = require("@fino/regex")

print(regex.replace_all([[(\w+)\((\d+)\)]], "tea(2), cake(10)", "$2 x $1"))
print(regex.replace_all("[0-9]+", "tea 2, cake 10", function(match)
    return tostring((tonumber(match.text) or 0) * 2)
end))
```

<!-- sample: output -->

```text
2 x tea, 10 x cake
tea 4, cake 20
```

## Put a hyphen in a Lua pattern

`fino check` warns about the string patterns `[%d-]` and `[%s-]`.

<!-- sample: file=dates.luau -->

```luau
--!strict
print(string.match("due 2026-12-30", "[%d-]+"))
```

```sh
fino check dates.luau
```

<!-- sample: stderr -->

```text
dates.luau:2:38: FormatString: Invalid match pattern: character range can't include character sets
print(string.match("due 2026-12-30", "[%d-]+"))
                                     ^
```

Inside `[]`, a hyphen makes a range such as `a-z`. A class such as `%d` cannot be the start or the end of a range, so the checker takes the hyphen for a mistake. It is a warning: the exit status is 0, and the pattern matches digits and hyphens when the script runs. Write `%-` for a hyphen to avoid the warning.

```luau
--!strict
print(string.match("due 2026-12-30", "[%d%-]+"))
print((string.gsub("green tea - hot", "[%s%-]+", "_")))
```

<!-- sample: output -->

```text
2026-12-30
green_tea_hot
```

## Count the characters of a string

`#text` counts bytes. In UTF-8, a letter such as `ï` takes more than one byte. `utf8.len` counts the code points, which are the characters of most text. `string.sub` cuts at bytes too, so use `utf8.offset` to find where a character starts.

```luau
--!strict
local word = "naïve"
print(#word, utf8.len(word))

local function first(text: string, count: number): string
    local after = utf8.offset(text, count + 1)
    return if after == nil then text else string.sub(text, 1, after - 1)
end
print(first(word, 3), first(word, 9))

for _, code in utf8.codes("né") do
    print(utf8.char(code))
end
print(utf8.len("caf\xE9"))
```

<!-- sample: output -->

```text
6	5
naï	naïve
n
é
nil	4
```

For text that is not valid UTF-8, `utf8.len` returns `nil` and the position of the first wrong byte. `utf8.codes` raises an error for such text, and `utf8.offset` can. Test text from outside with `utf8.len` first. An accent that is stored separately from its letter counts as one more, and so does each part of a combined emoji. `string.upper` and `string.lower` change only the letters A to Z. The cookbook script [text-table](../../crates/fino/examples/cookbook/text-table.luau) uses `utf8.len` to align columns. [Sort text](arrays.md#sort-text)

## Convert timestamps

`os.time()` returns the current time in seconds and `os.date` formats it. `time.now()` returns it in milliseconds. `os.date` uses the local time zone. A `!` at the start of the format selects UTC.

```luau
--!strict
local time = require("@fino/time")

local today = os.date("%Y-%m-%d")
local file = `backup-{today}.txt`
print(file)

local day = 24 * 60 * 60
local noon = 1798632000
print(os.date("!%Y-%m-%d %H:%M", noon), os.date("!%Y-%m-%d", noon - day))
print(time.format_rfc3339(noon * 1000))
assert(time.format_rfc3339(time.now()) ~= "")
```

<!-- sample: output -->

```text
backup-...-...-....txt
2026-12-30 12:00	2026-12-29
2026-12-30T12:00:00Z
```

`os.time() - day` is the same time yesterday. `@fino/time` converts RFC 3339 timestamps, which many APIs use. It counts milliseconds, so multiply seconds by 1000. `time.now()` is a wall clock, which can jump when the clock of the computer is set. To measure how long something takes, use the difference between two calls of `os.clock()`.

`require("@fino/time").parse_rfc3339(text)` returns signed Unix milliseconds. `format_rfc3339(millis)` returns a UTC timestamp with uppercase `T` and `Z`, omitting zero fractional seconds and trimming trailing fractional zeros. Both operations are deterministic in the CLI and a caller-owned VM.

```luau
local time = require("@fino/time")
local millis = time.parse_rfc3339("1969-12-31T18:59:59.999-05:00")
assert(millis == -1)
assert(time.format_rfc3339(millis) == "1969-12-31T23:59:59.999Z")
```

The accepted RFC 3339 profile uses a four-digit year, a `T` or `t` separator, seconds from 00 to 59, an optional fraction of one to three digits, and a required `Z`, `z` or numeric offset. Maximum input length is 29 bytes. A `-00:00` offset identifies the same instant as UTC. The UTC result must fall in years 0000 through 9999. Formatting accepts finite integral milliseconds in that same range. [Timestamp grammar](https://www.rfc-editor.org/rfc/rfc3339#section-5.6) · [Strict fixture](../../crates/fino/examples/runtime-compat/fino-time.luau)

## Encode binary strings as Base64

`require("@fino/base64").encode(bytes)` accepts up to 3 MiB of arbitrary Luau string bytes and returns standard RFC 4648 Base64 text. The encoder uses the `+` and `/` alphabet, writes the required `=` padding and omits line breaks. `decode(text)` accepts up to 4 MiB of canonical encoded text and returns the original bytes, including NUL and invalid UTF-8. Empty strings round-trip.

```luau
local base64 = require("@fino/base64")
local bytes = string.char(0, 255, 254, 251)
assert(base64.encode(bytes) == "AP/++w==")
assert(base64.decode("AP/++w==") == bytes)
```

Missing or excess padding, whitespace, nonalphabet characters and nonzero unused bits in the final group raise errors. Luau callers with a buffer can convert it with `buffer.tostring` or wrap decoded bytes with `buffer.fromstring`. [RFC 4648](https://www.rfc-editor.org/rfc/rfc4648#section-4) · [Strict fixture](../../crates/fino/examples/runtime-compat/fino-base64.luau)

## Compress gzip data

`require("@fino/gzip").compress(bytes)` returns one gzip member. It accepts up to 4 MiB of Luau string bytes, including empty strings, NUL and invalid UTF-8. `decompress(stream)` accepts up to 5 MiB of compressed data and returns up to 4 MiB of raw bytes across all members. [RFC 1952](https://www.rfc-editor.org/rfc/rfc1952) · [Strict fixture](../../crates/fino/examples/runtime-compat/fino-gzip.luau)

```luau
local gzip = require("@fino/gzip")
local parts = gzip.compress("first") .. gzip.compress(string.char(0, 255))
assert(gzip.decompress(parts) == "first" .. string.char(0, 255))
```

The decoder verifies each member’s CRC32 and uncompressed size before returning the complete result. An empty input stream, truncated member, damaged trailer or trailing nonmember bytes raises an error. An encoded empty member decompresses to an empty string. Optional filename and comment header fields may each contain up to 65,535 bytes.

## Compute a SHA-256 checksum

`require("@fino/hash").sha256(bytes)` returns the 64 lowercase hexadecimal digits of the SHA-256 digest. It hashes up to 16 MiB of Luau string bytes, including NUL and invalid UTF-8, and checks for interruption every 64 KiB. Pass `buffer.tostring(data)` to hash a Luau buffer. [SHA-256 specification](https://csrc.nist.gov/pubs/fips/180-4/upd1/final) · [Strict fixture](../../crates/fino/examples/runtime-compat/fino-hash.luau)

```luau
local hash = require("@fino/hash")
assert(hash.sha256("abc") == "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
```

For a file or for more data, `hash.sha256_file(ctx, path)` returns the digest of a file of any size, and `hash.sha256_hasher()` returns a hasher that takes data in pieces through `update` and gives the digest from `finish`. Neither holds the whole of the data in memory. [Reference](../reference/hash.md)

```luau
local hash = require("@fino/hash")
local hasher = hash.sha256_hasher()
hasher.update("a")
hasher.update("bc")
assert(hasher.finish() == hash.sha256("abc"))
```
