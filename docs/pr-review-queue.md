# Read Fino’s PR review queue

The read-only queue shows which pull requests need attention and who is next. Start at the root of a trusted Fino checkout on Unix with `fino` installed on `PATH`.

## Run the live queue

Live reads require `gh` on `PATH`, authenticated to github.com with read access to `joshrotenberg/fino`. They use the `--jq` filter built into `gh`.

```sh
fino scripts/pr-review-queue.luau
```

A successful scan lists open PRs, including drafts, in number order. An empty queue prints `No open pull requests.` and exits with status 0. If there is no stdout, run `echo "$?"` immediately. A nonzero status means the scan failed. Check stderr for the cause.

## Read a row

This example is entirely synthetic, including the comment URL. Seven tabs separate eight fields.

```text
#9001	open	0123456789abcdef0123456789abcdef01234567	"Handle empty input"	held for fix	PR owner	0123456789abcdef0123456789abcdef01234567	https://github.com/joshrotenberg/fino/pull/9001#issuecomment-9001001
```

| Columns | What they tell you |
| --- | --- |
| 1–2 | PR number and state (`draft` for drafts, `open` for other open PRs). |
| 3–4 | Full SHA of the current head commit and the JSON-quoted PR title. A tab in the title appears as `\t`. |
| 5–6 | Current action and the person or role expected to act next. |
| 7–8 | SHA covered by the decision and the URL of its conversation comment. A dash (`-`) means that field is unavailable. |

Here the two SHAs match, so the PR owner has a fix pending on the current commit.

- Without a decision, an open PR shows `needs review` and a draft shows `await handoff`.
- `held for fix` means a fix is pending (`hold`). `await decision` means a question is open (`discuss`).
- A confirmed `clear` decision appears as `cleared for merge` on an open PR or `mark ready` on a draft. These are status labels only.
- `needs fresh review` means the linked decision covers a different commit. Compare columns 3 and 7.
- `correct handoff` flags a malformed decision. Column 7 is `-` and column 8 still links to the comment.
- `refresh queue` means the PR appeared during the scan or a clearance could not be confirmed. Rerun the queue.

## Confirm a live row

Run the live queue again and independently list all open PRs.

```sh
gh api --hostname github.com --method GET --paginate \
  'repos/joshrotenberg/fino/pulls?state=open&per_page=100' \
  --jq '.[] | {number, draft, head: .head.sha, title}'
```

Match each PR number, draft flag, full head SHA and title to columns 1–4, regardless of order. The two lists should contain the same PRs. For an empty queue, this `gh` filter produces no stdout and exits 0. Compare that with Fino’s `No open pull requests.` message. A nonzero status invalidates the comparison.

If there are open PRs, pick a live row, preferably one with a decision URL. Replace `123` with its number without `#`. Read the PR and its conversation separately.

```sh
pr=123
gh api --hostname github.com --method GET "repos/joshrotenberg/fino/pulls/$pr" \
  --jq '{number, state, draft, head: .head.sha, title}'
gh api --hostname github.com --method GET --paginate \
  "repos/joshrotenberg/fino/issues/$pr/comments?per_page=100" \
  --jq '.[] | {url: .html_url, role: .author_association, first: (.body | split("\n")[0])}'
```

1. Check that the PR is still open and all 40 characters of `head` match column 3.
2. Only `OWNER`, `MEMBER` and `COLLABORATOR` comments count. If column 8 has a URL, find that exact comment. For a valid decision, compare its full SHA with column 7. A decision for a previous head calls for fresh review. A malformed marker shows `correct handoff` with a dash in column 7.
3. Compare the action in column 5 with the selected marker. A current hold, discussion, or confirmed open clearance takes its next owner from after `|`. A cleared draft stays with its PR owner. `needs fresh review` keeps the default owner for the PR state, `coordinator` for open PRs and `PR owner` for drafts. `correct handoff` and `refresh queue` go to the coordinator. A later malformed marker can supersede an earlier clearance.

For `needs review` or `await handoff`, verify that no qualifying decision appears. If any read fails or the data changes between reads, repeat the comparison with fresh data.

## Run the reproducible fixtures offline

The fixtures substitute local replies for GitHub. They require the standalone `jq` executable on `PATH` to test the comment filter. No GitHub credentials are needed.

```sh
fino test scripts/pr-review-queue.test.luau
```

Expect a test summary with zero failures and zero suite errors. These cases cover empty queues, changed heads and failed reads independently of live PRs.

For the marker rules and review protocol, see [Develop Fino with Fino](agent-tooling-spec.md#develop-fino-with-fino).
