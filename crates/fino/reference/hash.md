Compute SHA-256 digests.

SHA-256 is the only algorithm. `sha256` hashes one string of up to 16 MiB. `sha256_file` hashes a file of any size, and `sha256_hasher` takes data in pieces. Neither holds the whole of it in memory.

## sha256

Returns the SHA-256 digest of `bytes` as 64 lowercase hexadecimal characters. The string can hold any bytes. An empty string has a digest too.

Raises when the input is larger than 16 MiB (16777216 bytes) or is not a string. A buffer is refused, so convert it with `buffer.tostring` first.

A digest shows whether data changed. It is not a safe way to store passwords, because SHA-256 is fast to guess against.

```luau
--!strict
local hash = require("@fino/hash")

print(hash.sha256("abc"))
print(hash.sha256("abc") == hash.sha256("abd"))

local ok, message = pcall(hash.sha256, string.rep("a", 16 * 1024 * 1024 + 1))
print(ok, message)
```

```text
ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad
false
false	hash.sha256: input exceeds 16 MiB
```

For more data than this, use `sha256_file` or `sha256_hasher`.

## sha256_file

Returns the SHA-256 digest of the file at `path` as 64 lowercase hexadecimal characters. It must be a regular file, or a link to one. It can have any size, because it is read in pieces of 64 KiB. Other tasks of a scope wait while it reads.

The function reads nothing itself. It calls `ctx.fs.sha256_file(path)`, which the disk provider has. A host that embeds Fino with its own `ctx.fs` supplies it: a function that takes the path, returns the digest as a string and does not yield. A value that it raises and that is not a string, such as a table, reaches the caller as it was raised. The type of the context asks only for `fs`, so `fino check` does not find a host without this function.

Raises when the file cannot be opened or read, with the function and the path in the message, and for a directory, a pipe or a device. Raises too when the context has no `fs`, or when its host does not provide `fs.sha256_file` or gets something other than a string from it.

To check a file, compare its digest with the expected one. Digests from other tools can have uppercase letters, so change them to lowercase first.

```text file=release.txt
fino
```

```luau
--!strict
-- fino: script
local hash = require("@fino/hash")
local host = require("@fino/host")
local ctx = host.arguments(...)

local expected = "BFB4DE38D9BD561FDE702E0A07CF2A877DCA750435A89FEB499C3F3D5F782AA7"
print(hash.sha256_file(ctx, "release.txt") == string.lower(expected))
```

```text
true
```

## sha256_hasher

Returns a new hasher. Call `update` for each piece of the data, in order, and then `finish` for the digest. The digest is the one that `sha256` gives for the pieces joined.

Use it for data that arrives in parts, such as the chunks of a response or the output of a program.

```luau
--!strict
local hash = require("@fino/hash")

local hasher = hash.sha256_hasher()
hasher.update("a")
hasher.update("bc")
print(hasher.finish() == hash.sha256("abc"))
print(pcall(hasher.update, "d"))
```

```text
true
false	hasher.update: the hasher has already finished
```

## type Hasher

A hash in progress. Call its functions with a dot.

- `update`: adds `bytes` to the data. The string can have any size and hold any bytes. It raises for a value that is not a string, and after `finish`.
- `finish`: returns the digest of all the pieces as 64 lowercase hexadecimal characters. It works once, and raises when called again.
