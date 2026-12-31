# Build a standalone Luau executable

Paste this block into a POSIX shell with `fino` on `PATH` and `mktemp` available. You can start outside a Fino checkout. The temporary filesystem (`$TMPDIR` or `/tmp`) must allow execution.

The entry exports `main(ctx, argv)`. Its literal `require("./join")` lets both the checker and the builder find `join.luau` beside `main.luau`. The helper inserts `|` between arguments so you can see which words belong together.

```sh
(
  set -eu
  tmp=${TMPDIR:-/tmp}
  case $tmp in
    /*) ;;
    *) tmp=$PWD/$tmp ;;
  esac
  demo=$(mktemp -d "$tmp/fino-standalone.XXXXXXXX") || exit 1
  trap 'rm -rf "${demo:?}"' 0
  trap 'exit 1' HUP INT TERM

  src=$demo/input
  build=$demo/build
  mkdir "$src" "$build" "$demo/recipient"

  cat >"$src/join.luau" <<'LUA'
--!strict
return function(args: {string}): string
    return table.concat(args, "|")
end
LUA

  cat >"$src/main.luau" <<'LUA'
--!strict
local join = require("./join")

return {
    main = function(_ctx: unknown, argv: {string})
        print(join(argv))
    end,
}
LUA

  fino check "$src/main.luau"
  fino build "$src/main.luau" -o "$build/args-source"
  fino build --bytecode "$src/main.luau" -o "$build/args-bytecode"

  mv "$build/args-source" "$build/args-bytecode" "$demo/recipient/"
  rm -r "$src" "$build"
  (
    cd "$demo/recipient" || exit 1
    export PATH=
    ./args-source --help "two words"
    ./args-bytecode --help "two words"
  )
)
```

The check and both builds are silent on success. Only the two apps write to stdout.

<!-- sample: output -->

```text
--help|two words
--help|two words
```

Both apps receive `--help` literally and `two words` as one argument. Every argument reaches the script. `FINO_REPL=1 ./args-source` opens the REPL after the program runs.

All calls to `fino` happen before the directory change, so a relative entry in `PATH` works. The recipient runs both files with an empty `PATH` after the inputs and build directory are gone. The outer subshell cleans up the temporary directory on exit.

## What to send

Send either executable for this example. Each contains the runner and its Luau VM, so the recipient can run it without installing Fino. The default build bundles the module sources. `--bytecode` precompiles them and leaves the sources out. Module, function and field names, string constants and line numbers stay in the bytecode, so an error still names the file and line. In a bytecode app started with `FINO_REPL=1`, `:source` reports that the app's functions have no source. Use the default build to keep it.

Build with a runner for the recipient’s operating system and architecture. `fino build` does not cross-compile. Keep bytecode with the runner that compiled it and rebuild from source when changing runners.

If your program reads data files or invokes external programs, supply those files and programs separately on the recipient’s machine. On Unix, when `@fino/process.run` invokes a program by name, put the directory containing that program on the recipient’s `PATH`. If the command cannot be found at launch, the spawn diagnostic names it. [Relocation test](../crates/fino/tests/build.rs)

## Include small static byte strings

Store small, fixed binary data in a Luau module as Base64. This example
`asset.luau` returns a byte string containing NUL, invalid UTF-8 and CRLF.

<!-- sample: file=asset.luau -->

```luau
--!strict
return require("@fino/base64").decode("AEZpbm//gA0KAA==")
```

Load it with `require("./asset")` from the entry script. Both build formats
include the module and can decode it after the original source is removed.
Rebuild the executable when the data changes. The Base64 decoder accepts up to
4 MiB of encoded input, yielding at most 3 MiB of data. To send the bytes to
stdout, use `@fino/io.write` with the host context and pipe or redirect the
output. A Windows console expects UTF-8.
[Relocation test](../crates/fino/tests/build.rs)
