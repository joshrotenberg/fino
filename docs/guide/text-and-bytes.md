# Text, time and bytes

Luau's own `string` functions cover most text work: `string.split`, `string.find`, `string.gsub` with [Lua patterns](https://luau.org/library#string-library), `string.format`. The modules on this page add regular expressions, timestamps, Base64, gzip and checksums. They take strings and need no `ctx`.

Every function, option and limit: [`regex`](../reference/regex.md), [`time`](../reference/time.md), [`base64`](../reference/base64.md), [`gzip`](../reference/gzip.md) and [`hash`](../reference/hash.md) in the module reference.

## Find a regular-expression match

```luau
--!strict
local regex = require("@fino/regex")

local match = regex.find([[\d{4}-\d{2}-\d{2}]], "released on 2026-12-30")
if match ~= nil then
    print(match.text, match.start, match.finish)
end
print(regex.find("(?i)TEA", "green tea") ~= nil, regex.find("x+", "green tea"))
```

<!-- sample: output -->

```text
2026-12-30	13	22
true	nil
```

`require("@fino/regex").find(pattern, text)` returns the first match as a read-only record with `text`, `start` and `finish` fields, or `nil` on a miss. The positions are one-based UTF-8 byte indices, both inclusive, so `string.sub(text, match.start, match.finish)` returns the matched text. For an empty match, `finish == start - 1`. [Strict example](../../crates/fino/examples/runtime-compat/fino-regex.luau) · [CLI and embedding tests](../../crates/fino/tests/regex.rs)

Each call compiles a Rust regex and searches one UTF-8 string. Unicode classes, alternation and inline flags are supported. Backreferences, look-around and malformed syntax raise errors. Limits are 4 KiB of pattern text and 1 MiB of input text. The approximate compiled-size limit is 4 MiB for inputs through 256 KiB, then decreases inversely with the input length to 1 MiB at maximum input size. Fino checks for interruption around compilation and search. [Pattern syntax](https://docs.rs/regex/1.13.2/regex/#syntax) · [Pinned runtime comparison](../runtime-compatibility.md#regular-expression-matching)

## Convert timestamps

`os.time()` returns the current time in seconds and `os.date` formats it. `os.date` uses the local time zone. A `!` at the start of the format selects UTC.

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
assert(time.format_rfc3339(os.time() * 1000) ~= "")
```

<!-- sample: output -->

```text
backup-...-...-....txt
2026-12-30 12:00	2026-12-29
2026-12-30T12:00:00Z
```

`os.time() - day` is the same time yesterday. `@fino/time` converts RFC 3339 timestamps, which many APIs use. It counts milliseconds, so multiply seconds by 1000.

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
