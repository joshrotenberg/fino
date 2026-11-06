#!/usr/bin/env fino
;; Parse before loading the report or touching inputs. Library/task callers keep
;; their ordinary positional APIs; this entry alone owns command options.
(local cli (require :fino.cli))
(local spec {:name :summarize.fnl
             :description "Report byte, line and word counts for explicit files. Use -- before option-shaped filenames."
             :operand :FILE
             :options [{:name :help :short :h :kind :flag
                        :description "Show this help without reading input files."}]})
(local (parsed failure) (cli.parse spec arg))
(when failure (error failure.message 0))
(if parsed.options.help
    (do
      (print (cli.help spec))
      (values))
    (do
      (assert (> (# parsed.arguments) 0)
              "Usage: summarize.fnl FILE [FILE ...] (use --help for options)")
      (local summary (require :report.summary))
      (local workspace (summary.report parsed.arguments))
      ;; Read every input before printing: a missing later file leaves stdout
      ;; empty. Earlier reads remain ordinary effects, not a transaction.
      (print (workspace.format))
      workspace))
