# Luau Analysis 0.748

Analysis sources, the parser, and dependency headers from [Luau 0.748](https://github.com/luau-lang/luau/tree/0.748), commit 3d91c9d5c280c95bfc4be63aac46012cf861d394. The release archive SHA-256 is `810b13d1480a7a2efa66fe356d7e551d2ba3548823a69a4df5a6597f2beb35e5`.

Fino compiles Analysis with a separately named parser so checker flags can follow the upstream analyzer without changing runtime parser flags. The parser source has one guard around duplicate definitions for shared parse errors. A few upstream trailing spaces were removed. The checker uses private flag names to keep the runtime's named flags accessible to Rust hosts. Fino links against the existing Luau compiler and VM from `mlua-sys` and `luau0-src 0.24.1+luau748`. When updating Luau, update these sources and headers together with the Cargo lock and compare diagnostics against the matching `luau-analyze` release. See [the upstream license](LICENSE.txt).
