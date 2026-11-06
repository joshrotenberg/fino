#!/usr/bin/env fino
;; Run only after prepare.py has composed the explicit optional dependency tree.
(local workspace ((. (require :schema_workspace) :new)))
(when (rawget _G :repl)
  ((require :schema_repl) workspace))
(local scenario (or (. arg 1) :good))
(assert (not (. arg 2)) "Usage: run.fnl [good|invalid|limit|bad-config|bad-callback|one-result|extra-nil|none|nil]")
(local outcome (workspace.try scenario))
(if outcome.ok
    (print (string.format "returned=%d" outcome.values.n))
    (error (or (workspace.explain outcome.report workspace.labels) outcome.report) 0))
workspace
