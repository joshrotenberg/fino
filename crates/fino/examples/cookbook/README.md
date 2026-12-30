# Cookbook

Small scripts for everyday jobs, written against the public Fino API. Each one is a single file in strict mode. Run a script with `fino FILE` and check it with `fino check FILE`. The commands below assume a `fino` built with the `mcp` and `sqlite` features and this directory as the working directory. The last column names what you would otherwise use for the same job.

A failed script exits with status 1 and prints the error with a stack traceback. The `platforms` and `commands` lists in [cases](cases) name the scripts that need a Unix system or a command on `PATH`.

[Add a script](cases/README.md) · [Integration test](../../tests/cookbook.rs) · [Friction notes in #195](https://github.com/joshrotenberg/fino/issues/195)

<!-- index:start -->

## Files and directories

| Script | What it does | Command | Replaces |
| --- | --- | --- | --- |
| [dir-summary](dir-summary.luau) | Walk a directory and total file sizes by extension. | `fino dir-summary.luau [DIRECTORY]` | a Python `os.walk` loop with a `Counter` keyed by `os.path.splitext` |
| [find-duplicates](find-duplicates.luau) | List files with the same content, and the space the extra copies use. | `fino find-duplicates.luau [DIRECTORY]` | `find . -type f -size +0 -exec sha256sum {} + \| sort \| uniq -w64 -D` (shell) |
| [rename-files](rename-files.luau) | Rename the files in a directory with a Lua pattern, and show the plan first. | `fino rename-files.luau [--write] DIRECTORY PATTERN REPLACEMENT` | `rename -n 's/\.jpeg$/.jpg/' *.jpeg` (Perl) or a shell loop over `mv` |

## Text and data formats

| Script | What it does | Command | Replaces |
| --- | --- | --- | --- |
| [config-edit](config-edit.luau) | Bump the integer `build` key of a TOML file without rewriting the rest. | `fino config-edit.luau FILE` | `sed -i` over a config file, which can also change a key in another table (shell) |
| [csv-group](csv-group.luau) | Read CSV with a header, group rows by one column and total another. | `fino csv-group.luau FILE GROUP_COLUMN SUM_COLUMN` | a Python `csv.DictReader` loop with a `defaultdict(float)` |
| [env-check](env-check.luau) | Compare a .env file with its example and name the missing and extra keys. | `fino env-check.luau [ENV_FILE] [EXAMPLE_FILE]` | `diff <(cut -d= -f1 .env \| sort) <(cut -d= -f1 .env.example \| sort)` (Bash) |
| [json-reshape](json-reshape.luau) | Read a JSON array of objects on stdin and keep the named fields. | `fino json-reshape.luau FIELD [FIELD ...] < input.json` | `jq 'map({name, id})' rows.json` (shell) |
| [markdown-toc](markdown-toc.luau) | Rebuild the table of contents between two markers in a Markdown file. | `fino markdown-toc.luau FILE` | `npx markdown-toc -i README.md` (Node.js) |

## Processes and pipelines

| Script | What it does | Command | Replaces |
| --- | --- | --- | --- |
| [pipeline](pipeline.luau) | Run a shell-style pipeline with a deadline: count unique words in a file. | `fino pipeline.luau FILE` | `tr -s '[:space:]' '\n' < FILE \| sort -u \| wc -l` (shell) |
| [retry](retry.luau) | Run a command until it succeeds, waiting twice as long after each failure. | `fino retry.luau ATTEMPTS FIRST_DELAY_SECONDS COMMAND [ARG ...]` | `for i in 1 2 4 8; do make deploy && break; sleep $i; done` (shell) |

## Git

| Script | What it does | Command | Replaces |
| --- | --- | --- | --- |
| [git-log](git-log.luau) | Wrap an external command and reshape its output as JSON. | `fino git-log.luau [COUNT]` | `git log -5 --format=%h%x09%an%x09%s \| jq -R 'split("\t")'` (shell) |
| [merged-branches](merged-branches.luau) | List local branches already merged into a base branch, and delete them on request. | `fino merged-branches.luau [--delete] [BASE]` | `git branch --merged main \| grep -vE '^[*+]\|main' \| xargs git branch -d` (shell) |

## HTTP and networking

| Script | What it does | Command | Replaces |
| --- | --- | --- | --- |
| [http-fetch](http-fetch.luau) | Fetch a URL, check the status and print one field of the JSON body. | `fino http-fetch.luau URL FIELD` | `curl -fsS --max-time 10 URL \| jq -r .name` (shell) |
| [link-check](link-check.luau) | Request every http link in Markdown files and list the broken ones. | `fino link-check.luau [--timeout SECONDS] FILE [FILE ...]` | `grep -ohE 'https?://[^)>" ]+' *.md \| sort -u \| xargs -n1 curl -fsSIL` (shell) |
| [serve-dir](serve-dir.luau) | Serve a directory over HTTP on this machine, with an index of its files. | `fino serve-dir.luau [DIRECTORY] [PORT]` | `python3 -m http.server --bind 127.0.0.1 8000` (Python) |

## Concurrency and time

| Script | What it does | Command | Replaces |
| --- | --- | --- | --- |
| [wait-for-port](wait-for-port.luau) | Wait until a TCP port accepts connections, or fail after a timeout. | `fino wait-for-port.luau HOST PORT [TIMEOUT_SECONDS]` | `until nc -z localhost 5432; do sleep 0.1; done` (shell) |

## SQLite

| Script | What it does | Command | Replaces |
| --- | --- | --- | --- |
| [csv-to-sqlite](csv-to-sqlite.luau) | Load a CSV file with a header into a new SQLite table. | `fino csv-to-sqlite.luau CSV DATABASE TABLE` | `sqlite3 shop.db '.import --csv items.csv items'` (shell) |
| [sqlite-counter](sqlite-counter.luau) | Keep state between runs: count how often each name has been seen. | `fino sqlite-counter.luau DATABASE NAME` | `sqlite3 visits.db "INSERT ... ON CONFLICT DO UPDATE ..."` (shell) |

## Testing, MCP and small tools

| Script | What it does | Command | Replaces |
| --- | --- | --- | --- |
| [flags](flags.luau) | Parse flags and positional arguments, and print help. | `fino flags.luau [--shout] [--times N] NAME` | the `argparse` preamble of a Python script |
| [mcp-tool](mcp-tool.luau) | One MCP tool: count the words in a string. | `fino --mcp mcp serve --root . mcp-tool.luau` | a FastMCP server with one `@mcp.tool()` function (Python) |

<!-- index:end -->

## Notes

- `config-edit.luau` changes the digits of one line and checks the result by decoding it again. Encoding the decoded document would drop comments, key order and `[table]` headers, and would turn date values into strings.
