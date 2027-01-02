# Cookbook

Small scripts for everyday jobs, written against the public Fino API. Each one is a single file in strict mode. Run a script with `fino FILE` and check it with `fino check FILE`. The commands below assume a `fino` built with the `mcp` and `sqlite` features and this directory as the working directory. The last column names what you would otherwise use for the same job.

For wrong usage, a script says what is wrong on stderr, without a stack traceback, and exits with status 2. An expected failure, such as a missing input file, bad data or a request that fails, ends with a short message on stderr, without a stack traceback. The header of each script lists the statuses it uses: 2 for such a failure where 1 already means a result, such as a difference, and otherwise 1. Anything else, such as a fault in the script or of the system, exits with status 1 and prints the error with a stack traceback. The `platforms` and `commands` lists in [cases](cases) name the scripts that need a Unix system or a command on `PATH`.

[Add a script](cases/README.md) · [Integration test](../../tests/cookbook.rs) · [Friction notes in #195](https://github.com/joshrotenberg/fino/issues/195)

<!-- index:start -->

## Files and directories

| Script | What it does | Command | Replaces |
| --- | --- | --- | --- |
| [backup-copy](backup-copy.luau) | Copy a directory to a dated backup and keep only the newest backups. | `fino backup-copy.luau [--prune] SOURCE BACKUPS KEEP [DATE]` | `cp -a notes "backups/notes-$(date +%F)"; ls -d backups/notes-* \| sort -r \| tail -n +8 \| xargs rm -rf` (shell) |
| [clean-build-dirs](clean-build-dirs.luau) | Find the `target`, `node_modules` and `dist` directories below a directory, and delete them on request. | `fino clean-build-dirs.luau [--delete] DIRECTORY` | `find . -type d \( -name target -o -name node_modules -o -name dist \) -prune -exec rm -rf {} +` (shell) |
| [compare-dirs](compare-dirs.luau) | List the files that are only in one of two directories or differ, and fail if there are any. | `fino compare-dirs.luau LEFT RIGHT` | `diff -rq LEFT RIGHT` (shell) |
| [count-lines](count-lines.luau) | Count the lines of code below a directory by file extension, without blank lines. | `fino count-lines.luau [DIRECTORY]` | `git ls-files '*.rs' \| xargs cat \| grep -c '[^[:space:]]'` for each extension (shell) |
| [dir-summary](dir-summary.luau) | Walk a directory and total file sizes by extension. | `fino dir-summary.luau [DIRECTORY]` | a Python `os.walk` loop with a `Counter` keyed by `os.path.splitext` |
| [empty-dirs](empty-dirs.luau) | List the directories that hold no files at any depth, and delete them on request. | `fino empty-dirs.luau [--delete] DIRECTORY` | `find DIRECTORY -mindepth 1 -type d -empty -delete`, which enters `.git` too (shell) |
| [find-duplicates](find-duplicates.luau) | List files with the same content, and the space the extra copies use. | `fino find-duplicates.luau [DIRECTORY]` | `find . -type f -size +0 -exec sha256sum {} + \| sort \| uniq -w64 -D` (shell) |
| [largest-files](largest-files.luau) | Print the largest files below a directory, with their size in bytes. | `fino largest-files.luau [DIRECTORY] [COUNT]` | `find . -type f -printf '%s  %p\n' \| sort -rn \| head -n 10` (shell, with GNU find) |
| [link-dotfiles](link-dotfiles.luau) | Link the dotfiles of a directory into a home directory, and leave everything that exists alone. | `fino link-dotfiles.luau DOTFILES [HOME]` | `for f in ~/dotfiles/.[!.]*; do ln -s "$f" ~/; done` (shell) or GNU Stow |
| [log-rotate](log-rotate.luau) | Rotate a log: FILE becomes FILE.1, FILE.1 becomes FILE.2, and only KEEP old logs stay. | `fino log-rotate.luau [--write] FILE KEEP` | `for n in 2 1; do [ -e app.log.$n ] && mv -f app.log.$n app.log.$((n + 1)); done; mv app.log app.log.1` (shell) |
| [new-project](new-project.luau) | Create a project from a template directory, with `{{name}}` filled in. | `fino new-project.luau TEMPLATE DESTINATION` | `cp -r template app && grep -rl '{{name}}' app \| xargs sed -i 's/{{name}}/app/g'` (shell) or Cookiecutter (Python) |
| [old-files](old-files.luau) | List the files not changed for a number of days, oldest first, and delete them on request. | `fino old-files.luau [--delete] DIRECTORY DAYS` | `find DIRECTORY -type f -mtime +29 -delete` for 30 days, because find rounds down to whole days (shell) |
| [organize-by-type](organize-by-type.luau) | Move the files of a directory into folders named after their extension. | `fino organize-by-type.luau [--write] DIRECTORY` | `for f in *.*; do [ -f "$f" ] && mkdir -p "${f##*.}" && mv -n "$f" "${f##*.}/"; done` (shell) |
| [rename-files](rename-files.luau) | Rename the files in a directory with a Lua pattern, and show the plan first. | `fino rename-files.luau [--write] DIRECTORY PATTERN REPLACEMENT` | `rename -n 's/\.jpeg$/.jpg/' *.jpeg` (Perl) or a shell loop over `mv` |
| [replace-in-files](replace-in-files.luau) | Replace a text in every file that matches a glob, and show the counts first. | `fino replace-in-files.luau [--write] DIRECTORY GLOB OLD NEW` | `grep -rlI --exclude-dir=.git --include='*.md' OLD docs \| xargs sed -i 's/OLD/NEW/g'` (shell) |
| [search-files](search-files.luau) | Search the files below a directory for a text, and print path, line number and line. | `fino search-files.luau TEXT [DIRECTORY]` | `grep -rnIF --exclude-dir=.git --exclude-dir=node_modules TEXT .` (shell) |
| [split-file](split-file.luau) | Split a file into numbered parts of at most LINES lines: big.csv.001, big.csv.002 and so on. | `fino split-file.luau FILE LINES` | `split -l 1000 big.csv big.csv.` (shell) |
| [sync-dir](sync-dir.luau) | Copy the new and changed files of a directory to another one, and leave extra files there alone. | `fino sync-dir.luau [--write] SOURCE DESTINATION` | `rsync -rcni --exclude=.git SOURCE/ DESTINATION/`, then again without `-n` (shell) |
| [tree](tree.luau) | Print a directory as an indented tree, down to a depth limit. | `fino tree.luau [DIRECTORY] [DEPTH]` | `tree -a -L 2 src`, or `find src -maxdepth 2` where `tree` is not installed (shell) |

## Text and data formats

| Script | What it does | Command | Replaces |
| --- | --- | --- | --- |
| [access-log-top](access-log-top.luau) | Show the most requested paths and the status codes in a web server log. | `fino access-log-top.luau FILE [COUNT]` | `awk '{print $7}' access.log \| cut -d'?' -f1 \| sort \| uniq -c \| sort -rn \| head` (shell) |
| [config-edit](config-edit.luau) | Bump the integer `build` key of a TOML file without rewriting the rest. | `fino config-edit.luau FILE` | `sed -i` over a config file, which can also change a key in another table (shell) |
| [config-validate](config-validate.luau) | Check that a TOML, YAML or JSON file has the keys it needs with the right types, and list every problem. | `fino config-validate.luau FILE KEY:TYPE [KEY:TYPE ...]` | a script with `tomllib` and a row of `isinstance` checks (Python) |
| [csv-clean](csv-clean.luau) | Trim the cells of a CSV file and drop blank and repeated rows. | `fino csv-clean.luau FILE > clean.csv` | `sed 's/^ *//; s/ *$//; s/ *, */,/g; /^,*$/d' contacts.csv \| awk '!seen[$0]++'` for a file without quoted cells (shell) |
| [csv-group](csv-group.luau) | Read CSV with a header, group rows by one column and total another. | `fino csv-group.luau FILE GROUP_COLUMN SUM_COLUMN` | a Python `csv.DictReader` loop with a `defaultdict(float)` |
| [csv-join](csv-join.luau) | Join two CSV files on a key column that both have. | `fino csv-join.luau LEFT RIGHT KEY` | `join -t, -1 2 -2 1 <(tail -n +2 orders.csv \| sort -t, -k2,2) <(tail -n +2 customers.csv \| sort -t, -k1,1)` (Bash) |
| [csv-to-json](csv-to-json.luau) | Turn a CSV file with a header into a JSON array of objects. | `fino csv-to-json.luau FILE` | `python3 -c 'import csv,json,sys; print(json.dumps(list(csv.DictReader(sys.stdin))))' < items.csv` (Python) |
| [env-check](env-check.luau) | Compare a .env file with its example and name the missing and extra keys. | `fino env-check.luau [ENV_FILE] [EXAMPLE_FILE]` | `diff <(cut -d= -f1 .env \| sort) <(cut -d= -f1 .env.example \| sort)` (Bash) |
| [extract-emails](extract-emails.luau) | Print the unique e-mail addresses in a text file, sorted and in lower case. | `fino extract-emails.luau FILE` | `grep -oE '[[:alnum:]._%+-]+@[[:alnum:]-]+(\.[[:alnum:]-]+)+' notes.txt \| tr A-Z a-z \| sort -u` (shell) |
| [fill-template](fill-template.luau) | Fill ${NAME} in a text file from the environment, and fail when a name is not set. | `fino fill-template.luau TEMPLATE > OUTPUT` | `envsubst < deploy.yaml.tmpl > deploy.yaml`, which fills a missing name with nothing (shell) |
| [front-matter](front-matter.luau) | List the date, file and title of Markdown posts from their front matter, newest first. | `fino front-matter.luau DIRECTORY` | `grep -m1 -H '^date:' posts/*.md \| sort -t: -k3 -r`, and again for the titles (shell) |
| [json-diff](json-diff.luau) | List the keys that were added, removed or changed between two JSON files. | `fino json-diff.luau OLD NEW` | `diff <(jq -S . old.json) <(jq -S . new.json)` (Bash) |
| [json-get](json-get.luau) | Print the value at a path such as items.0.name in a JSON file. | `fino json-get.luau FILE PATH` | `jq -r '.items[0].name' order.json` (shell) |
| [json-merge](json-merge.luau) | Merge an override JSON file into a base file and print the result. | `fino json-merge.luau BASE OVERRIDE > merged.json` | `jq -s '.[0] * .[1]' base.json override.json` (shell) |
| [json-reshape](json-reshape.luau) | Read a JSON array of objects on stdin and keep the named fields. | `fino json-reshape.luau FIELD [FIELD ...] < input.json` | `jq 'map({name, id})' rows.json` (shell) |
| [json-to-csv](json-to-csv.luau) | Turn a JSON array of objects into CSV with the columns you name. | `fino json-to-csv.luau FILE COLUMN [COLUMN ...]` | `jq -r '["name","price"], (.[] \| [.name, .price]) \| @csv' items.json` (shell) |
| [jsonl-filter](jsonl-filter.luau) | Keep the JSON Lines records on stdin where a field has a value. | `fino jsonl-filter.luau FIELD VALUE < events.jsonl` | `jq -c 'select(.level == "error")' events.jsonl` (shell) |
| [log-levels](log-levels.luau) | Count the lines of a log by level and show the last error. | `fino log-levels.luau FILE` | `grep -oE '\b(DEBUG\|INFO\|WARN\|ERROR)\b' app.log \| sort \| uniq -c; grep ERROR app.log \| tail -1` (shell) |
| [markdown-toc](markdown-toc.luau) | Rebuild the table of contents between two markers in a Markdown file. | `fino markdown-toc.luau FILE` | `npx markdown-toc -i README.md` (Node.js) |
| [toml-to-json](toml-to-json.luau) | Convert a TOML file to JSON. Dates become text. | `fino toml-to-json.luau FILE` | `python3 -c 'import json,sys,tomllib; print(json.dumps(tomllib.load(sys.stdin.buffer)))' < Cargo.toml` (Python) |
| [yaml-to-json](yaml-to-json.luau) | Convert a YAML file to JSON, and name the line of a syntax error. | `fino yaml-to-json.luau FILE` | `python3 -c 'import json,sys,yaml; print(json.dumps(yaml.safe_load(sys.stdin)))' < ci.yml` (Python with PyYAML) |

## Processes and pipelines

| Script | What it does | Command | Replaces |
| --- | --- | --- | --- |
| [check-all](check-all.luau) | Run several checks, keep going after a failure, and end with a pass or fail table. | `fino check-all.luau COMMAND_LINE ...` | `for c in "make lint" "make test"; do sh -c "$c" \|\| bad=1; done; test -z "$bad"` (shell) |
| [load-env](load-env.luau) | Run a command with the variables of a .env file. | `fino load-env.luau [--stdin] ENV_FILE COMMAND [ARG ...]` | `set -a; . ./.env; set +a; npm start` (shell) |
| [pipeline](pipeline.luau) | Run a shell-style pipeline with a deadline: count unique words in a file. | `fino pipeline.luau FILE` | `tr -s '[:space:]' '\n' < FILE \| sort -u \| wc -l` (shell) |
| [prefix-output](prefix-output.luau) | Run programs together and put the name of each in front of its lines. | `fino prefix-output.luau NAME=COMMAND_LINE ...` | `npm run dev 2>&1 \| sed 's/^/web: /' & cargo run 2>&1 \| sed 's/^/api: /' & wait` (shell) |
| [retry](retry.luau) | Run a command until it succeeds, waiting twice as long after each failure. | `fino retry.luau ATTEMPTS FIRST_DELAY_SECONDS COMMAND [ARG ...]` | `for i in 1 2 4 8; do make deploy && break; sleep $i; done` (shell) |
| [run-parallel](run-parallel.luau) | Run a command once for each line of standard input, N at a time, and report the failures. | `fino run-parallel.luau N COMMAND [ARG ...] < LINES` | `xargs -P 4 -I{} gzip -k {} < files.txt` (shell) |
| [tee-log](tee-log.luau) | Run a command, show its output and also save it to a file, and fail when the command fails. | `fino tee-log.luau LOG_FILE COMMAND [ARG ...] < /dev/null` | `set -o pipefail; make 2>&1 \| tee build.log` (Bash) |
| [watch-run](watch-run.luau) | Run a command now and again each time a file changes, until Ctrl-C or until the file is removed. | `fino watch-run.luau FILE COMMAND [ARG ...]` | `echo notes.md \| entr make html` (entr) |
| [with-timeout](with-timeout.luau) | Run a command and stop it, with the processes it started, when it takes more than SECONDS. | `fino with-timeout.luau SECONDS COMMAND [ARG ...]` | `timeout -s KILL 30 make test` (shell with GNU coreutils) |

## Git

| Script | What it does | Command | Replaces |
| --- | --- | --- | --- |
| [changed-tests](changed-tests.luau) | Print the tests to run for the files changed against a base branch, one path per line. | `fino changed-tests.luau [BASE]` | `git diff --name-only main... \| grep '^tests/' \| xargs pytest` (shell) |
| [changelog](changelog.luau) | Write a Markdown changelog of the commits since the last tag, grouped by Conventional Commits type. | `fino changelog.luau [SINCE]` | `git log --format='- %s (%h)' "$(git describe --tags --abbrev=0)..HEAD" \| sort` (shell) |
| [commit-message-check](commit-message-check.luau) | Check a commit message against Conventional Commits and list every problem. | `fino commit-message-check.luau MESSAGE_FILE` | `head -1 "$1" \| grep -qE '^(feat\|fix\|docs)(\(.+\))?!?: .{1,60}$'` (shell) |
| [git-authors](git-authors.luau) | Print commits, added lines and removed lines for each author, most commits first. | `fino git-authors.luau [REVISION_RANGE]` | `git shortlog -sn --no-merges HEAD` and `git log --numstat \| awk` (shell) |
| [git-log](git-log.luau) | Wrap an external command and reshape its output as JSON. | `fino git-log.luau [COUNT]` | `git log -5 --format=%h%x09%an%x09%s \| jq -R 'split("\t")'` (shell) |
| [merged-branches](merged-branches.luau) | List local branches already merged into a base branch, and delete them on request. | `fino merged-branches.luau [--delete] [BASE]` | `git branch --merged main \| grep -vE '^[*+]\|main' \| xargs git branch -d` (shell) |
| [next-version](next-version.luau) | Print the next semantic version, from the Conventional Commits since the last vX.Y.Z tag. | `fino next-version.luau` | `git describe --tags --abbrev=0 \| awk -F. '{print $1 "." $2 "." $3 + 1}'` (shell) |
| [repos-status](repos-status.luau) | Show the branch, changed files and unpushed commits of each repository in a directory. | `fino repos-status.luau [DIRECTORY]` | `for d in ~/src/*/; do echo "$d"; git -C "$d" status -sb; done` (shell) |

## System

| Script | What it does | Command | Replaces |
| --- | --- | --- | --- |
| [disk-alert](disk-alert.luau) | List filesystems that are more than LIMIT percent full, and fail when there are any. | `fino disk-alert.luau LIMIT [MOUNT ...]` | `df -P \| awk 'NR > 1 && $5+0 > 90 {print $6, $5; bad=1} END {exit bad}'` (shell) |
| [kill-port](kill-port.luau) | Show the processes that listen on a TCP port, and signal them on request. | `fino kill-port.luau [--signal NAME] PORT` | `lsof -ti tcp:3000 -s tcp:listen \| xargs kill` (shell) |
| [tool-versions](tool-versions.luau) | Check that the tools a project needs are installed and new enough, and list all of them. | `fino tool-versions.luau NAME[=MINIMUM] ...` | `command -v jq \|\| exit 1; printf '%s\n' 2.30 "$v" \| sort -VC` for each tool (shell) |

## HTTP and networking

| Script | What it does | Command | Replaces |
| --- | --- | --- | --- |
| [api-pages](api-pages.luau) | Read every page of a JSON API and write the items as one array. | `fino api-pages.luau URL` | a `curl -sD headers` loop that greps `rel="next"`, then `jq -s add` (shell) |
| [download](download.luau) | Download a file and keep it only when its SHA-256 matches. | `fino download.luau URL FILE SHA256` | `curl -fsSL -o FILE URL && echo "SHA256  FILE" \| sha256sum -c` (shell) |
| [github-releases](github-releases.luau) | Print the latest release of a GitHub repository, with its date and files. | `fino github-releases.luau [--base-url URL] OWNER/REPO` | `curl -fsS https://api.github.com/repos/OWNER/REPO/releases/latest \| jq -r .tag_name` (shell) |
| [health-check](health-check.luau) | Request several URLs at once and print the status and the time of each. | `fino health-check.luau [--timeout SECONDS] URL [URL ...]` | `for u in URL ...; do curl -so /dev/null -m 5 -w '%{http_code} %{time_total} %{url}\n' "$u"; done` (shell) |
| [http-fetch](http-fetch.luau) | Fetch a URL, check the status and print one field of the JSON body. | `fino http-fetch.luau URL FIELD` | `curl -fsS --max-time 10 URL \| jq -r .name` (shell) |
| [link-check](link-check.luau) | Request every http link in Markdown files and list the broken ones. | `fino link-check.luau [--timeout SECONDS] FILE [FILE ...]` | `grep -ohE 'https?://[^)>" ]+' *.md \| sort -u \| xargs -n1 curl -fsSIL` (shell) |
| [mock-api](mock-api.luau) | Serve canned JSON replies from a file, to test a client without the real API. | `fino mock-api.luau ROUTES_FILE [PORT]` | an `http.server` handler with a dictionary of canned replies (Python) |
| [port-scan](port-scan.luau) | Print which of the given ports on this machine accept connections. | `fino port-scan.luau PORT\|FIRST-LAST [...]` | `for p in 3000 5432 8080; do nc -z 127.0.0.1 $p && echo $p; done` (shell) |
| [post-json](post-json.luau) | Post the JSON on stdin to a URL with a bearer token, and print the reply. | `API_TOKEN=... fino post-json.luau URL < body.json` | `curl -fsS -H "Authorization: Bearer $API_TOKEN" --json @- URL < body.json` (shell) |
| [redirect-trace](redirect-trace.luau) | Show the status and address of each step in a redirect chain. | `fino redirect-trace.luau URL` | `curl -sIL URL \| grep -iE '^(HTTP\|location)'` (shell) |
| [retry-after](retry-after.luau) | Fetch a URL, and after a 429 or 503 wait as long as the server asks before the next try. | `fino retry-after.luau URL [ATTEMPTS] [TIMEOUT_SECONDS]` | `curl -fsS --retry 5 URL` (shell) |
| [serve-dir](serve-dir.luau) | Serve a directory over HTTP on this machine, with an index of its files. | `fino serve-dir.luau [DIRECTORY] [PORT]` | `python3 -m http.server --bind 127.0.0.1 8000` (Python) |
| [tcp-send](tcp-send.luau) | Send one line to a TCP service and print the first line of its reply. | `fino tcp-send.luau HOST PORT LINE [TIMEOUT_SECONDS]` | `echo PING \| nc -w 5 localhost 6379 \| head -n 1` (shell) |
| [webhook-receiver](webhook-receiver.luau) | Receive JSON webhooks on this machine and append each one to a JSON Lines file. | `WEBHOOK_TOKEN=... fino webhook-receiver.luau FILE [PORT]` | a Python `http.server` handler with a `do_POST` that appends to a file |

## Concurrency and time

| Script | What it does | Command | Replaces |
| --- | --- | --- | --- |
| [fetch-all](fetch-all.luau) | Fetch the URLs on stdin, at most N at once, and print the bodies in the input order. | `fino fetch-all.luau N [TIMEOUT_SECONDS] < urls.txt` | `xargs -n 1 -P 4 curl -fsS < urls.txt`, which mixes the bodies (shell) |
| [iso-age](iso-age.luau) | Print the days and hours between two RFC 3339 times, such as 2026-01-02T03:04:05Z. | `fino iso-age.luau TIME [TIME]` | `echo $(( ($(date -d "$2" +%s) - $(date -d "$1" +%s)) / 3600 ))` with GNU date (shell) |
| [poll-until](poll-until.luau) | Poll a job URL until the `status` in its JSON is "done", with a deadline. | `fino poll-until.luau URL [TIMEOUT_SECONDS] [INTERVAL_SECONDS]` | `until curl -fsS URL \| jq -e '.status == "done"'; do sleep 5; done` (shell) |
| [rate-limit](rate-limit.luau) | Run a command for each line on stdin, and start at most N per second. | `fino rate-limit.luau N COMMAND [ARG ...] < items.txt` | `while read -r id; do ./sync "$id" < /dev/null; sleep 0.2; done < ids.txt` (shell) |
| [slowest-steps](slowest-steps.luau) | Run the named steps in a file and print how long each took, the slowest first. | `fino slowest-steps.luau STEPS_FILE` | `time` before each line of a CI script, and reading the log (shell) |
| [wait-for-port](wait-for-port.luau) | Wait until a TCP port accepts connections, or fail after a timeout. | `fino wait-for-port.luau HOST PORT [TIMEOUT_SECONDS]` | `until nc -z localhost 5432; do sleep 0.1; done` (shell) |

## SQLite

| Script | What it does | Command | Replaces |
| --- | --- | --- | --- |
| [csv-to-sqlite](csv-to-sqlite.luau) | Load a CSV file with a header into a new SQLite table. | `fino csv-to-sqlite.luau CSV DATABASE TABLE` | `sqlite3 shop.db '.import --csv items.csv items'` (shell) |
| [markdown-search](markdown-search.luau) | Search the Markdown files below a directory for words, and print the best matches first. | `fino markdown-search.luau DIRECTORY WORD...` | `grep -rilw --include='*.md' WORD notes` (shell), which does not rank the files |
| [sqlite-counter](sqlite-counter.luau) | Keep state between runs: count how often each name has been seen. | `fino sqlite-counter.luau DATABASE NAME` | `sqlite3 visits.db "INSERT ... ON CONFLICT DO UPDATE ..."` (shell) |
| [sqlite-migrate](sqlite-migrate.luau) | Apply numbered .sql files to a SQLite database, each one once and in order. | `fino sqlite-migrate.luau DATABASE DIRECTORY` | `for f in migrations/*.sql; do sqlite3 app.db < "$f"; done` (shell) |
| [sqlite-query](sqlite-query.luau) | Run a query on a SQLite database and print the rows as an aligned table. | `fino sqlite-query.luau DATABASE SQL [VALUE ...]` | `sqlite3 -header -column shop.db 'SELECT * FROM items'` (shell) |
| [sqlite-to-csv](sqlite-to-csv.luau) | Print a SQLite table as CSV with a header. NULL becomes an empty field. | `fino sqlite-to-csv.luau DATABASE TABLE > table.csv` | `sqlite3 -header -csv shop.db 'SELECT * FROM items' > items.csv` (shell) |
| [todo](todo.luau) | Keep a list of tasks: add one, list the open ones and finish one by number. | `fino todo.luau add TEXT \| list \| done NUMBER` | `todo.sh add`, `todo.sh ls` and `todo.sh do` from todo.txt (shell) |
| [url-cache](url-cache.luau) | Print a web page, and fetch it again only when the saved copy is old. | `fino url-cache.luau DATABASE URL [MAX_AGE_SECONDS]` | `find page.html -mmin -60 \| grep -q . \|\| curl -fsS -o page.html URL` (shell) |

## Reports and encoding

| Script | What it does | Command | Replaces |
| --- | --- | --- | --- |
| [bar-chart](bar-chart.luau) | Draw a text bar chart from name,value lines on standard input. | `du -sk * \| awk '{print $2 "," $1}' \| fino bar-chart.luau [WIDTH]` | `awk -F, '{printf "%-12s ", $1; for (i = 0; i < $2; i++) printf "#"; print ""}'` (shell) |
| [checksums](checksums.luau) | Write a SHA256SUMS file for a directory, or verify the files against it. | `fino checksums.luau [--check] DIRECTORY` | `sha256sum * > SHA256SUMS` and `sha256sum -c SHA256SUMS` (shell) |
| [data-uri](data-uri.luau) | Turn an image into a data: URI for CSS or HTML. The image can have up to 3 MiB. | `fino data-uri.luau IMAGE` | `echo "data:image/png;base64,$(base64 -w0 logo.png)"` (shell) |
| [gzip-logs](gzip-logs.luau) | Compress the .log files in a directory, check each result and remove the original. | `fino gzip-logs.luau [--write] DIRECTORY` | `gzip logs/*.log && gzip -t logs/*.gz` (shell) |
| [html-report](html-report.luau) | Turn the JSON report of Vitest or Jest into one HTML page. | `fino html-report.luau RESULTS.json > report.html` | a script with `json.load`, `html.escape` and an f-string template (Python) |
| [jwt-decode](jwt-decode.luau) | Print the header and claims of a JSON Web Token and say when it expires. | `pbpaste \| fino jwt-decode.luau` | `cut -d. -f2 \| tr _- /+ \| base64 -d 2>/dev/null \| jq .` (shell) |
| [text-table](text-table.luau) | Turn a CSV file with a header into a Markdown table with even columns. | `fino text-table.luau FILE` | `sed 's/,/ \| /g; s/^/\| /; s/$/ \|/' prices.csv` and a separator row by hand (shell) |

## Testing, MCP and small tools

| Script | What it does | Command | Replaces |
| --- | --- | --- | --- |
| [flags](flags.luau) | Read options and an argument, and print help and errors. | `fino flags.luau [--shout] [--times N] [--style STYLE] NAME` | the `argparse` preamble of a Python script |
| [invoice-total](invoice-total.luau) | Total an item,quantity,price CSV file and add tax, in whole cents. | `fino invoice-total.luau FILE TAX_PERCENT` | `awk -F, '{s += $2 * $3} END {printf "%.2f\n", s * 1.19}' invoice.csv` (shell) |
| [junit-summary](junit-summary.luau) | List failed tests and the total time from `go test -json`, and fail when any failed. | `go test -json ./... \| fino junit-summary.luau` | `jq -r 'select(.Action == "fail" and .Test) \| .Package + " " + .Test'` (shell) |
| [mcp-notes](mcp-notes.luau) | An MCP tool that finds the lines with a word in a notes file below its root. | `fino --mcp mcp serve --root NOTES_DIRECTORY mcp-notes.luau` | a FastMCP server with a `search_notes` tool around `Path.read_text` (Python) |
| [mcp-tool](mcp-tool.luau) | One MCP tool: count the words in a string. | `fino --mcp mcp serve --root . mcp-tool.luau` | a FastMCP server with one `@mcp.tool()` function (Python) |
| [semver-compare](semver-compare.luau) | Compare two semantic versions, or sort the versions on standard input. | `fino semver-compare.luau VERSION VERSION` | `sort -V`, which puts 1.0.0-rc.1 after 1.0.0 (shell) |

<!-- index:end -->

## Notes

- `config-edit.luau` changes the digits of one line and checks the result by decoding it again. Encoding the decoded document would drop comments, key order and `[table]` headers, and would turn date values into strings.
