#!/usr/bin/env fino
;; Parse before loading the report or touching inputs. Library/task callers keep
;; their ordinary positional APIs; this entry alone owns command options.
(local cli (require :fino.cli))
(local spec {:name :summarize.fnl
             :description "Report byte, line and word counts for explicit files. Use -- before option-shaped filenames."
             :operand :FILE
             :options [{:name :help :short :h :kind :flag
                        :description "Show this help without reading input files."}
                       {:name :format :kind :string :metavar :FORMAT
                        :description "Output format: text or json (default text)."}]})
(local (parsed failure) (cli.parse spec arg))
(when failure (error failure.message 0))
(local format (or parsed.options.format :text))
(assert (or (= format :text) (= format :json)) "--format must be text or json")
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
      (local output
        (if (= format :json)
            (let [(text encoding-error) (workspace.json)]
              (assert text (and encoding-error encoding-error.message))
              text)
            (workspace.format)))
      ;; Data errors include buffered flush failures. Native Lua stdout keeps
      ;; standalone/embedding semantics; this does not change global print.
      (local (written write-error) (io.stdout:write output "\n"))
      (assert written (.. "report output write failed: " (or write-error "unknown error")))
      (local (flushed flush-error) (io.stdout:flush))
      (assert flushed (.. "report output flush failed: " (or flush-error "unknown error")))
      workspace))
