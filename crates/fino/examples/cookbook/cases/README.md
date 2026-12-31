# Cookbook cases

Every script `NAME.luau` in the parent directory has one manifest here, `NAME.toml`. The [cookbook test](../../../tests/cookbook.rs) lists the directory, runs `fino check` on each script, runs each case and compares the result. Adding a script means adding these two files.

## Add a script

1. Write `NAME.luau`. Start with `--!strict` and a header comment.

   ```luau
   --!strict
   -- One line that says what the script does.
   -- Usage: fino NAME.luau FILE
   -- Replaces: `the shell command` or a short name of the Python, Lune or Babashka script
   ```

   A script needs no `-- fino: script` line. The scripts that have one work the same without it.

2. Write `cases/NAME.toml` with at least one success case and one failure case for each platform.
3. Run the script's cases. The files are read when the test runs, so nothing is compiled again after an edit.

   ```sh
   FINO_COOKBOOK=NAME cargo test --locked -p fino --features mcp,sqlite --test cookbook every_script
   ```

4. Rebuild the index in the cookbook README from the repository root.

   ```sh
   target/debug/fino scripts/cookbook-index.luau
   ```

## Example

```toml
job = "Files and directories"

[[case]]
name = "copies"
args = ["a.txt", "b.txt"]
files = { "a.txt" = "one\n" }
stdout = "wrote b.txt\n"
after = { "b.txt" = "ONE\n" }

[[case]]
name = "needs arguments"
status = 2
stderr = "usage: NAME.luau FROM TO\n"
```

Each case runs in its own empty directory. A case fails when stdout differs, when the exit status differs, when stderr has text the case does not mention, or when the script creates, changes or removes a file the case does not mention. Files under `.git` are not compared, so check a change to a repository with `verify`. Changes to file modes, to `HOME` and outside the case directory are not seen.

## Script keys

| Key | Meaning |
| --- | --- |
| `job` | Section of the cookbook README. The list is in [cookbook-index.luau](../../../../../scripts/cookbook-index.luau). |
| `platforms` | `["linux", "macos"]` for a script that needs Unix. The default is all three, with `"windows"`. The list needs `linux` or `macos`, because the required CI jobs run there. |
| `commands` | Programs that must be on `PATH`. The test fails when one is missing. |
| `features` | `sqlite` or `mcp`. A build without the feature skips the script. |
| `never_fails` | Why the script has no failure case. |
| `command` | Arguments to `fino` in place of the script path. |

## Case keys: input

| Key | Meaning |
| --- | --- |
| `name` | Shown in failures. |
| `platforms` | Limits one case. An empty list is an error. |
| `args`, `stdin`, `env` | What the script receives. |
| `files` | Files to create. End a name with `/` for an empty directory. |
| `modified` | Modification times, such as `{ "a.txt" = "2026-01-02T03:04:05Z" }`. |
| `setup` | Commands to run first, such as `[["git", "init", "--quiet"], ["{fino}", "{script}", "x.db"]]`. They must succeed. |
| `stubs` | Stand-in programs placed first on `PATH`. The key is a plain file name. The value is the body of a `sh` script. Unix only. |
| `http` | Replies of a local server at `{http}`. |
| `client`, `stop` | Requests to a script that serves HTTP. |
| `timeout_s` | Default 60. The limit for the script, and for each `setup` and `verify` command. At the limit the harness kills the program and, on Linux and macOS, the programs it started. |

Git sees a fixed author `Cook <cook@example.com>`, a fixed date of 2026-01-02 03:04:05 UTC and the default branch `main`, so commit hashes are stable. `HOME` is an empty directory, `TZ` is `UTC` and `LC_ALL` is `C`.

## Case keys: result

| Key | Meaning |
| --- | --- |
| `status` | Exit status. Default 0. |
| `stdout` | Exact output. Default empty. |
| `stdout_json` | JSON text to compare as a value. Use it for JSON objects, because the order of encoded keys is not fixed. |
| `stdout_matches` | A regular expression for the whole output. Use it only for text that changes between runs. |
| `stderr` | Exact error output. Use it for a script that ends with `process.exit`, so that a traceback fails the case. |
| `stderr_contains` | A part of the error output. Use it for an error that prints a traceback. A nonzero status needs `stderr` or `stderr_contains`. |
| `after` | New or changed files and their exact content. End a name with `/` for a directory. |
| `after_links` | Symlinks and their targets. |
| `gone` | Files or directories the script removes. |
| `changed` | Files the script writes whose content is not compared, such as a database. Each one has to be new or different after the run. |
| `verify` | A command to run after the script, and its exact output. |

`verify` checks a result that is not plain text, such as a database or a Git repository. It runs once in the case directory, after the files are compared, and has to succeed.

```toml
verify = { run = ["git", "branch", "--format=%(refname:short)"], stdout = "main\n" }
```

Use `["{fino}", "-e", "..."]` to read a file with Fino.

## Text values

`stdin`, `stdout`, `files`, `after` and HTTP bodies take a string, `{ base64 = "..." }` for bytes, `{ repeat = "text", times = 1000 }`, or a list of these to join.

These names are replaced in every text value, argument and header: `{dir}` is the case directory, `{script}` the script, `{cookbook}` its directory, `{fino}` the runner, `{sep}` the path separator, `{http}` the URL of the local server without a final slash, `{http_port}` its port (it always listens on 127.0.0.1), `{closed_port}` a port below 1024 that refuses connections, and `{stalled_port}` a port where an attempt to connect gets no answer on Linux and macOS.

## HTTP

Each `http` entry is one reply. A request with no entry, or an entry with no request, fails the case. Entries for the same method and path are used in order, and the last one repeats.

```toml
[[case.http]]
path = "/items?page=2"     # with the query
method = "POST"            # default GET
status = 201               # default 200
headers = { etag = "abc" }
body = '{"id":1}'
delay_ms = 50
request_body = '{"name":"tea"}'                 # the script must send this
request_headers = { "content-type" = "application/json" } # lowercase names
```

For a script that serves, `client` lists requests sent in order after the script prints a line with its `http://127.0.0.1:PORT` address. `stop = true` then stops the script. Its exit status is not checked. Without `stop` the script has to end by itself.

```toml
stop = true
stdout_matches = 'serving http://127\.0\.0\.1:\d+/'
[[case.client]]
path = "/a.txt"
response = "one\n"
response_headers = { "content-type" = "text/plain" }
```

A client entry also takes `method`, `headers`, `body` and `status`.

When a script needs something a manifest cannot say, such as two clients at once or a WebSocket, add a Rust test to [cookbook.rs](../../../tests/cookbook.rs) for that part.
