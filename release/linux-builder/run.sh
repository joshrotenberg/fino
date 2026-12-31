#!/usr/bin/env bash
# Run a command in the image that the Linux archive is built in, from the
# current directory of this checkout. The host supplies the pinned Rust
# toolchain, the crates and the target directory, all under the same paths.
#
#   release/linux-builder/run.sh cargo build --locked --profile dist ...
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
checkout=$(cd "$here/../.." && pwd)
toolchain=$(rustc +1.100.1 --print sysroot)
cargo_home=${CARGO_HOME:-$HOME/.cargo}
mkdir -p "$cargo_home"

docker build --tag fino-linux-builder "$here" >&2
exec docker run --rm --init \
  --user "$(id -u):$(id -g)" \
  --volume "$checkout:$checkout" \
  --volume "$toolchain:$toolchain:ro" \
  --volume "$cargo_home:$cargo_home" \
  --env HOME=/tmp \
  --env "CARGO_HOME=$cargo_home" \
  --env "PATH=$toolchain/bin:/usr/bin:/bin" \
  --workdir "$PWD" \
  fino-linux-builder "$@"
