;; Ordinary functions; listing and static help never load this module.
(local summary (require :report.summary))

(fn hello [name]
  "Greet a name and return a live table; callable directly at the REPL too."
  (assert name "hello needs a name")
  (print (.. "Hello, " name "!"))
  {: name})

(fn report [...]
  "Report positional filenames and return the same workspace as summarize.fnl."
  (local workspace (summary.report [...]))
  (print (workspace.format))
  workspace)

(fn compare-reports [left right]
  "Compare existing workspaces without I/O; retain inputs by identity and snapshot right-minus-left counts."
  (local comparison {: left : right
                     :delta {:bytes (- right.bytes left.bytes)
                             :lines (- right.lines left.lines)
                             :words (- right.words left.words)}})
  (fn describe []
    "Describe the current comparison delta; inputs remain live, deltas are explicit snapshots."
    (string.format "DELTA (right - left): %+d bytes, %+d lines, %+d words"
                   comparison.delta.bytes comparison.delta.lines comparison.delta.words))
  (set comparison.describe describe)
  comparison)

(fn compare [left-file right-file ...]
  "Report LEFT, then RIGHT, then compare their returned workspaces. Stop on failure; prior output remains."
  (assert (and left-file right-file (= 0 (select :# ...)))
          "compare needs exactly LEFT RIGHT")
  ;; These are ordinary calls: no graph runner, serialization, retries or rollback.
  (local left (report left-file))
  (local right (report right-file))
  (local comparison (compare-reports left right))
  (print (comparison.describe))
  comparison)

{: hello : report : compare : compare-reports}
