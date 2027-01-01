# Run Fino from the archive

Choose the macOS arm64 archive for Apple Silicon or the Linux x86_64 archive
for a system with glibc 2.34 or newer, such as Ubuntu 22.04 or Debian 12.
Download the matching archive and the accompanying `sha256.sum`.
Compare its SHA-256 digest with that file using `shasum -a 256` on macOS
or `sha256sum` on Linux. Extract the archive and open its directory.

```sh
./fino --version
./fino check script.luau
./fino script.luau
./fino tasks run hello
```

The last two commands print `hello, Luau`. The task reads the included
`fino.toml` and forwards any arguments to the same script.
To run Fino from another directory, place the executable in a directory on
your PATH. Keep `LICENSE`, `LICENSE-MIT`, `LICENSE-APACHE` and
`THIRD-PARTY-NOTICES.txt` with your copy.

The macOS executable is not notarized by Apple. If macOS refuses to open a
copy that a browser downloaded, run `xattr -d com.apple.quarantine fino`.
