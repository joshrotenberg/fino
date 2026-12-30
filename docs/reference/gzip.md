<!-- Generated from crates/fino/reference/gzip.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# gzip

Compress and decompress bytes in the gzip format.

```luau
local gzip = require("@fino/gzip")
```

Each call takes a whole string and returns a whole string. There is no streaming form. Uncompressed data is limited to 4 MiB and gzip data to 5 MiB, in both directions. The module does not read or write `zip` or `tar` archives, or zlib data.

- [`gzip.compress`](#gzipcompress): Returns `bytes` as gzip data, which other gzip tools can read.
- [`gzip.decompress`](#gzipdecompress): Returns the original bytes of gzip data.

## gzip.compress

```luau
gzip.compress(bytes: string): string
```

Returns `bytes` as gzip data, which other gzip tools can read. The string can hold any bytes. An empty string gives a short, valid gzip string. Very short or random input can grow.

The compression level is fixed at the usual default, 6. The output holds no file name or time.

Raises when the input is larger than 4 MiB (4194304 bytes), when the output would be larger than 5 MiB (5242880 bytes), or when the input is not a string.

Example:

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local gzip = require("@fino/gzip")
local host = require("@fino/host")
local ctx = host.arguments(...)

local log = string.rep("GET /index.html 200\n", 1000)
fs.write(ctx, "access.log.gz", gzip.compress(log))

local packed = fs.read(ctx, "access.log.gz")
print(#log, #packed < 1000, gzip.decompress(packed) == log)
```

Output:

```text
20000	true	true
```

## gzip.decompress

```luau
gzip.decompress(gzip: string): string
```

Returns the original bytes of gzip data. When the data holds several gzip members one after another, as `cat a.gz b.gz` writes, the result is their contents joined together.

Raises when:

- the input is larger than 5 MiB (5242880 bytes) or is not a string
- the result would be larger than 4 MiB (4194304 bytes), so a small input that expands without end is stopped
- the input is empty, is not gzip data or is cut off
- other data follows the last member. The error is `gzip.decompress: trailing data after gzip stream`
- the checksum does not match the contents
- any other bytes follow the gzip data, zero bytes included

No partial result is returned.

Example:

```luau
--!strict
local gzip = require("@fino/gzip")

local packed = gzip.compress("first\n") .. gzip.compress("second")
print(gzip.decompress(packed))

local ok, message = pcall(gzip.decompress, "plain text")
print(ok, string.split(tostring(message), "\n")[1])
```

Output:

```text
first
second
false	runtime error: gzip.decompress: invalid gzip header
```
