#!/bin/sh
# Run from the checkout root on macOS arm64.
set -eu

checkout=$(pwd -P)
primary=$(git worktree list --porcelain | sed -n '1s/^worktree //p')
demo=$(mktemp -d /private/tmp/fino-install.XXXXXXXX)
export CARGO_TARGET_DIR="$demo/target"
cargo build --locked --release -p fino --bin fino
mkdir -p "$demo/author/bin" "$demo/home" "$demo/empty-path" "$demo/tmp" \
  "$demo/source-app" "$demo/bytecode-app"
cp "$CARGO_TARGET_DIR/release/fino" "$demo/author/bin/fino"
cp -R crates/fino/examples/line-total "$demo/author/project"

restricted() {
  app=$1
  shift
  /usr/bin/env -i LC_ALL=C HOME="$demo/home" PATH="$demo/empty-path" TMPDIR="$demo/tmp" \
    /usr/bin/sandbox-exec -D "APP=$app" -D "CHECKOUT=$checkout" \
    -D "PRIMARY=$primary" -D "TARGET=$CARGO_TARGET_DIR" -p '
      (version 1)
      (allow default)
      (deny file-read* (subpath (param "CHECKOUT")) (subpath (param "PRIMARY"))
                       (subpath (param "TARGET")))
      (deny process-exec)
      (allow process-exec (literal (param "APP")))
    ' "$app" "$@"
}

printf 'coffee 18.00\n' > "$demo/expected"
check_line_total() {
  restricted "$@" > "$demo/stdout" 2> "$demo/stderr"
  cmp "$demo/expected" "$demo/stdout"
  test ! -s "$demo/stderr"
  cat "$demo/stdout"
}

cd "$demo/author"
runner="$PWD/bin/fino"
# The negative controls must observe the OS denial, including for absolute paths.
restricted "$runner" -e '
  local ctx, argv = ...
  local function denied(ok, err)
    assert(not ok and tostring(err):find("Operation not permitted", 1, true), "expected an OS permission error")
  end
  for _, path in argv do
    denied(pcall(ctx.fs.read, path))
  end
  denied(pcall(ctx.process.run, {"/usr/bin/true"}, {}))
' "$checkout/README.md" "$primary/README.md" "$CARGO_TARGET_DIR/release/fino"

restricted "$runner" check project/main.luau
check_line_total "$runner" project/main.luau coffee
restricted "$runner" build project/main.luau -o source
restricted "$runner" build --bytecode project/main.luau -o bytecode
mv source "$demo/source-app/line-total"
mv bytecode "$demo/bytecode-app/line-total"
cd "$demo"
rm -r author
(cd source-app && check_line_total "$PWD/line-total" coffee)
(cd bytecode-app && check_line_total "$PWD/line-total" coffee)
echo "Local rehearsal files: $demo"
