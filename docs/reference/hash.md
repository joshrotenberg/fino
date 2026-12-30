<!-- Generated from crates/fino/reference/hash.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# hash

Compute SHA-256 digests.

```luau
local hash = require("@fino/hash")
```

SHA-256 is the only algorithm. The module hashes one whole string of up to 16 MiB. There is no streaming form, so it cannot hash larger data in parts.

- [`hash.sha256`](#hashsha256): Returns the SHA-256 digest of `bytes` as 64 lowercase hexadecimal characters.

## hash.sha256

```luau
hash.sha256(bytes: string): string
```

Returns the SHA-256 digest of `bytes` as 64 lowercase hexadecimal characters. The string can hold any bytes. An empty string has a digest too.

Raises when the input is larger than 16 MiB (16777216 bytes) or is not a string. A buffer is refused, so convert it with `buffer.tostring` first.

A digest shows whether data changed. It is not a safe way to store passwords, because SHA-256 is fast to guess against.

Example:

```luau
--!strict
local hash = require("@fino/hash")

print(hash.sha256("abc"))
print(hash.sha256("abc") == hash.sha256("abd"))

local ok, message = pcall(hash.sha256, string.rep("a", 16 * 1024 * 1024 + 1))
print(ok, string.split(tostring(message), "\n")[1])
```

Output:

```text
ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad
false
false	runtime error: hash.sha256: input exceeds 16 MiB
```

To check a file, read it and compare the digest with the expected one. Digests from other tools can have uppercase letters, so change them to lowercase first.

File `release.txt`:

```text
fino
```

Example:

```luau
--!strict
-- fino: script
local fs = require("@fino/fs")
local hash = require("@fino/hash")
local host = require("@fino/host")
local ctx = host.arguments(...)

local expected = "BFB4DE38D9BD561FDE702E0A07CF2A877DCA750435A89FEB499C3F3D5F782AA7"
local contents = fs.read_bounded(ctx, "release.txt", 16 * 1024 * 1024)
print(hash.sha256(contents) == string.lower(expected))
```

Output:

```text
true
```
