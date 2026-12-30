# Deliver findings from saved session reviews

Use these Luau scripts to deliver findings from a completed session turn across process restarts. The input is a version-1 session review with the observed session ID and turn, the independent reviewer’s provider and session ID, and a list of findings. Each finding carries severity, title, detail, and evidence. For reviewing a Git diff, use the separate [PR reviewer and its report format](agent-tooling-spec.md#run-an-independent-review).

The following example starts with one saved finding. Run it from a Fino checkout on Unix.

<!-- sample: checkout -->

```sh
examples=crates/fino/examples/review-checkpoints
state=$(mktemp -d)
cat > "$state/report.json" <<'JSON'
{"version":1,"session_id":"author-session","turn":1,"reviewer":"codex","reviewer_session_id":"reviewer-session","findings":[{"severity":"medium","title":"Missing final row","detail":"The last row is skipped when the file ends without a newline.","evidence":"A two-row fixture returns one row."}]}
JSON

fino "$examples/recover.luau" "$state/report.json"
fino "$examples/import.luau" "$PWD" "$state/report.json" "$state/follower.json"
fino "$examples/delivery.luau" pending "$state/follower.json"
fino "$examples/delivery.luau" ack "$state/follower.json" 1
fino "$examples/delivery.luau" pending "$state/follower.json"
```

The first `pending` call includes finding 1. Acknowledging that ID removes the delivered prefix. The last call has no pending findings. Use one writer per follower file. Each later report must use the same workspace path, observed session ID, reviewer provider, and reviewer session ID. Its turn number must exceed the last imported turn. Start a separate follower file when the observed session or the reviewer session changes. The queue holds at most 64 pending findings and the follower checkpoint is limited to 512 KiB. [Report schema](../crates/fino/examples/review-checkpoints/checkpoint.luau) · [Follower storage](../crates/fino/examples/review-checkpoints/follower.luau)
