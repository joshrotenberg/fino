# Taro

The compiler of [Taro](https://github.com/fino-run/taro) and the libraries of it that fino ships. [release.json](release.json) has the release, its commit and the SHA-256 of each file. The files are unedited, and a test checks that.

fino uses `compileWithMap` of `src/taro.luau` and the map it returns. `@taro/script` is [fino's own](../../crates/fino/taro/script.taro), because Taro's needs Lune.

To change the release, run `fino scripts/vendor-taro.luau TAG`, run the tests and name the release in the changelog. See [the license](LICENSE).
