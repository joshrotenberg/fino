# textstats source starter

This slice supplies ordinary source functions, seven test cases and explicit
fresh-copy preparation. Project configuration and check/test/build/verify task
integration follow the TR3 contract in the Fino checkout's docs/starter.md.

## Prepare a local copy

From the Fino checkout, choose a fresh destination whose parent exists.

```sh
FINO_SOURCE="$PWD"
FINO_STARTER_OUT="$FINO_SOURCE/target/textstats-source-demo"
FINO_BINARY="$FINO_SOURCE/target/debug/fino"
```

Preparation requires a Unix shell, cp/mkdir/dirname and the shasum executable
with SHA-256 check support. Current execution evidence is macOS. The staging
subshell checks frozen dependency bytes with the local shasum tool
before creating the destination. It copies explicit source libraries and the
complete selected Test.Builder source/notice/patch tree. Existing destinations
and symlinks reject before copying. Partial preparation leaves its files for
inspection, and another preparation uses a fresh destination.

<!-- fino-starter:stage -->
```sh
(
set -eu
test ! -e "$FINO_STARTER_OUT"
test ! -L "$FINO_STARTER_OUT"
(cd "$FINO_SOURCE" && shasum -a 256 -c examples/starter/dependencies.sha256)
mkdir "$FINO_STARTER_OUT"
for file in README.md NOTICE.md dependencies.sha256 src/main.fnl src/textstats.fnl tests/textstats_tests.fnl; do
  mkdir -p "$FINO_STARTER_OUT/$(dirname "$file")"
  cp "$FINO_SOURCE/examples/starter/$file" "$FINO_STARTER_OUT/$file"
done
mkdir -p "$FINO_STARTER_OUT/src/report" "$FINO_STARTER_OUT/lib/testing" \
  "$FINO_STARTER_OUT/lib/automation" "$FINO_STARTER_OUT/vendor" "$FINO_STARTER_OUT/notices"
cp "$FINO_SOURCE/examples/report/summary.fnl" "$FINO_STARTER_OUT/src/report/summary.fnl"
cp "$FINO_SOURCE/examples/testing/test_tools.fnl" "$FINO_STARTER_OUT/lib/testing/test_tools.fnl"
cp "$FINO_SOURCE/examples/testing/summary_tests.fnl" "$FINO_STARTER_OUT/lib/testing/summary_tests.fnl"
cp "$FINO_SOURCE/examples/project/src/prepare.fnl" "$FINO_STARTER_OUT/lib/automation/prepare.fnl"
for file in COPYRIGHT README.md CHANGES manifest.json src/Test/Builder.lua docs/testbuilder.md \
  rockspec/lua-testmore-0.3.7-1.rockspec compat/manifest.json compat/host-streams.patch compat/Test/Builder.lua; do
  mkdir -p "$FINO_STARTER_OUT/vendor/testmore/$(dirname "$file")"
  cp "$FINO_SOURCE/vendor/testmore/$file" "$FINO_STARTER_OUT/vendor/testmore/$file"
done
cp "$FINO_SOURCE/vendor/FENNEL-LICENSE" "$FINO_STARTER_OUT/notices/FENNEL-LICENSE"
cp "$FINO_SOURCE/vendor/argparse/LICENSE" "$FINO_STARTER_OUT/notices/ARGPARSE-LICENSE"
cp "$FINO_SOURCE/vendor/lunajson/LICENSE" "$FINO_STARTER_OUT/notices/LUNAJSON-LICENSE"
cp "$FINO_SOURCE/vendor/tinytoml/LICENSE" "$FINO_STARTER_OUT/notices/TINYTOML-LICENSE"
)
```

Source provenance and licensing limits are recorded in [NOTICE.md](NOTICE.md).
Preparation uses local files and ordinary shell copying. It performs no downloads.
The retained dependencies.sha256 names files in the supplying Fino checkout.
Run its verification there as the recipe does. Prepared paths are mapped by the
explicit copy commands. The recipe copies only the declared files, including the
complete selected ten-file Test.Builder tree.

## Run the source command

Use the prepared absolute paths from another directory with a caller data file.

```sh
printf 'one two\n' > notes.txt
"$FINO_BINARY" "$FINO_STARTER_OUT/src/main.fnl" notes.txt
"$FINO_BINARY" --no-init --no-history -i "$FINO_STARTER_OUT/src/main.fnl" notes.txt
```

The command prints `notes.txt: 8 bytes, 1 lines, 2 words.` and returns the original
editable row. Source scripts find sibling modules, while data paths use caller
cwd. FILE is exactly one literal argument, including an option-shaped filename.
The reader loads the entire file into memory for this small tool.

At the REPL, the original return is available as workspace.

```fennel
(= workspace (. script-results 1))
(set workspace.words 7)
(workspace.describe)
```

## Ordinary functions and cases

The textstats module exports count(TEXT, LABEL), read(FILE) and run(FILE), with
strict arity and nonempty UTF-8 labels/paths without NUL. count/read return the
actual report.summary row with a describe helper reading its live fields. run
adds checked output and flush. Missing or retyped numeric fields raise ordinary
formatting errors when described. Unexpected errors and interruption propagate.

The textstats_tests module exports cases(count), accepting the actual count
function. Construction runs no cases. It reuses the five summary cases and adds
live-description and binary/literal-label cases. The qualified test_tools.check
returns the original live test workspace with expected assertion failures as
data. test_tools.run adds checked summary/status ownership.

For direct calls in a configured host, import textstats from src, textstats_tests
from tests and testing.test_tools from lib. The engine root is
vendor/testmore/compat. Ordinary require/cache/preload behavior stays host-owned.
The source and test factories are inert on import, and optional libraries load
inside calls. Host workflow/project-task integration is the next slice.
