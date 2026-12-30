# Watch and rebuild

`@fino/fs.watch(ctx, scope, directory, recursive?)` opens a directory watcher in a task scope. Pass `true` to watch the directory tree. The watcher's `next()` waits for a change and yields to other tasks. Its `poll()` consumes a pending change and returns immediately.

The watcher coalesces filesystem notifications into a single pending change. Each wakeup tells the caller to read the current inputs. Creations, removals, renames, content changes, and backend requests to rescan all count as changes. A backend error raises on `poll()` or `next()` because the watch may have lost coverage. Keep the watched directory in place for the watch's lifetime. The scope releases the watcher on completion, failure, or cancellation. The Fino CLI and `fino::disk_filesystem` provide the watcher. [Notify's recommended platform backend](https://docs.rs/notify/9.0.0/notify/)

## Run the Luau example

<!-- sample: checkout background wait="first" -->

```sh
demo=$(mktemp -d)
printf 'first\n' > "$demo/message.txt"
cargo run --locked -p fino -- crates/fino/examples/watch-rebuild.luau \
  "$demo" 2000 0 /bin/cat "$demo/message.txt"
```

Edit `message.txt` from another terminal. The example starts with one build, then builds again after edits. The second argument is the timeout per build in milliseconds. The third limits the number of builds, with zero running until interrupted.

The watcher stays open across builds. Each build owns its child in a separate scope, streams stdout and stderr bytes to the corresponding terminal stream, and settles its child before starting another build. Changes during a build queue a rebuild. A short delay coalesces nearby changes before the next build reads its inputs. The deadline covers the child's exit and both output streams. A timeout ends the current build and returns to watching. Ctrl-C settles both the build and the watcher. Keep generated output outside the watched tree or route the watcher to source directories.

The integration test edits and atomically replaces a nested source file while the first child is still running. It checks live output on both streams, child reaping at the timeout, and a second build in the same CLI invocation. A second test sends SIGINT during a build, starts a fresh watcher, and interrupts it again while idle. [Luau example](../crates/fino/examples/watch-rebuild.luau) · [Unix integration tests](../crates/fino/tests/unix_process.rs)
