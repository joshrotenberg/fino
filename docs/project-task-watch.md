# Watch a project task

Open two terminals on Unix. Use a POSIX shell with `fino` on `PATH` and `mktemp` available. You can start outside a Fino checkout.

## Start the watcher in terminal 1

Paste this block to create two nested projects in a temporary directory. The parent defines an `outer` task and `app` defines `report`.

<!-- sample: background capture="fino_label:/.*label.luau" -->

```sh
(
  set -eu
  runner=$(command -v fino)
  case $runner in
    /*) ;;
    *) runner=$PWD/$runner ;;
  esac
  demo=$(mktemp -d "${TMPDIR:-/tmp}/fino-watch.XXXXXXXX")
  trap 'rm -rf "${demo:?}"' 0
  trap 'exit 130' INT

  mkdir -p "$demo/app/src"
  printf '%s\n' 'version = 1' '[tasks.outer]' 'file = "app/report.luau"' > "$demo/fino.toml"
  cd "$demo/app"
  printf '%s\n' 'version = 1' '[tasks.report]' 'file = "report.luau"' > fino.toml
  cat > report.luau <<'LUA'
--!strict
-- fino: script
local host = require("@fino/host")
local _, argv = host.arguments(...)
local label = require("./src/label")
print(label .. " " .. table.concat(argv, "|"))
LUA
  printf '%s\n' 'return "ready"' > src/label.luau

  cd "$demo/app/src"
  printf 'fino_label=%s\n' "$demo/app/src/label.luau"
  "$runner" tasks
  "$runner" tasks watch report --help "two words"
)
```

Copy the entire output line starting with `fino_label=` into terminal 2 and press Enter. This gives the second shell the absolute path to `app/src/label.luau`. Keep terminal 1 running and wait for these lines.

<!-- sample: log -->

```text
report
ready --help|two words
```

From `app/src`, Fino searches upward and stops at the nearest manifest, `app/fino.toml`. That's why `fino tasks` lists only `report`. The watcher runs `report` immediately. The `|` between arguments shows that `--help` arrived literally and `two words` stayed together.

## Edit the module in terminal 2

Run each command separately. Wait for its result in terminal 1 before continuing. Fino can combine nearby saves, and output can repeat.

```sh
printf '%s\n' 'return "edited"' > "${fino_label:?}"
```

Wait for `edited --help|two words`. Fino watches the selected manifest and the `.luau`, `.lua` and `.taro` files under `app/`. Each run reads the updated module.

Now make the module fail deliberately.

```sh
printf '%s\n' 'error("deliberate watch failure")' > "${fino_label:?}"
```

Wait for a diagnostic containing `deliberate watch failure`. The path and stack trace can vary. Leave the same watcher running and fix the module.

```sh
printf '%s\n' 'return "recovered"' > "${fino_label:?}"
```

When terminal 1 prints `recovered --help|two words`, press Ctrl-C there to stop watching. The subshell removes the temporary project.
