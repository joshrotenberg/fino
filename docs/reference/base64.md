<!-- Generated from crates/fino/reference/base64.md and the declarations in crates/fino/stdlib. Do not edit. Run: cargo run --locked -p fino --example reference -->

# base64

Encode bytes as Base64 text and decode them again.

```luau
local base64 = require("@fino/base64")
```

The module uses standard Base64: the letters `A` to `Z` and `a` to `z`, the digits, `+` and `/`, with `=` as padding at the end. Every 3 bytes become 4 characters. There is no option for the URL-safe alphabet, which has `-` and `_` instead, or for text without padding. Convert such text first, as the example for `base64.decode` does.

Each call works on a whole string. There is no streaming form.

- [`base64.encode`](#base64encode): Returns `bytes` as Base64 text, padded with `=` to a multiple of 4 characters and without line breaks.
- [`base64.decode`](#base64decode): Returns the bytes that `text` stands for.

## base64.encode

```luau
base64.encode(bytes: string): string
```

Returns `bytes` as Base64 text, padded with `=` to a multiple of 4 characters and without line breaks. The string can hold any bytes. An empty string gives an empty string.

Raises when the input is larger than 3 MiB (3145728 bytes) or is not a string.

Example:

```luau
--!strict
local base64 = require("@fino/base64")

print(base64.encode("Hello, Fino"))
print(base64.encode("a"), base64.encode("ab"), base64.encode("abc"))
print(base64.encode("\0\255"))
```

Output:

```text
SGVsbG8sIEZpbm8=
YQ==	YWI=	YWJj
AP8=
```

## base64.decode

```luau
base64.decode(text: string): string
```

Returns the bytes that `text` stands for. An empty string gives an empty string. The result can hold any bytes, so it is not always readable text.

The input must be exactly what an encoder writes. The call raises for a space or line break anywhere, a character outside the alphabet, missing or extra padding, and unused bits in the last character that are not zero. The error names the problem. For a wrong character it gives the offset, counted from 0. Missing padding gives `Invalid padding`. The call also raises when the input is larger than 4 MiB (4194304 bytes) or is not a string.

Example:

```luau
--!strict
local base64 = require("@fino/base64")

print(base64.decode("SGVsbG8sIEZpbm8="))

local ok, message = pcall(base64.decode, "SGVsbG8sIEZpbm8")
print(ok, string.split(tostring(message), "\n")[1])
```

Output:

```text
Hello, Fino
false	runtime error: base64.decode: Invalid padding
```

For text with line breaks, remove them first. For the URL-safe alphabet, replace the two characters and add the padding.

Example:

```luau
--!strict
local base64 = require("@fino/base64")

local function decode_url(text: string): string
    local standard = string.gsub(string.gsub(text, "-", "+"), "_", "/")
    return base64.decode(standard .. string.rep("=", -#standard % 4))
end

local wrapped = "SGVsbG8s\nIEZpbm8=\n"
print(base64.decode((string.gsub(wrapped, "%s", ""))))
print(decode_url("PDw_Pz4-"), decode_url("Zmlubw"))
```

Output:

```text
Hello, Fino
<<??>>	fino
```
