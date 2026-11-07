;; Ordinary project-owned workflows. Imports define functions without host effects.
;; Keep this guard aligned with fino.fnl without making setup import this module.
(fn path-argument [value label]
  (assert (and (= :string (type value)) (> (# value) 0)
               (not (string.find value "\0" 1 true)) (utf8.len value))
          (.. label " must be a nonempty UTF-8 string without NUL"))
  value)

(fn check [fino root ...]
  "Check exactly FINO ROOT using ten explicit ROOT-relative source paths, child cwd ROOT and EOF stdin. Retain original live process results/failures, stop on failure and emit no host summary. Check skips runtime bodies. Compile-time macros may run."
  (assert (= 0 (select :# ...)) "check expects exactly FINO ROOT")
  (path-argument fino :FINO)
  (path-argument root :ROOT)
  (local process (require :fino.process))
  (local sources ["fino.fnl" "src/main.fnl" "src/textstats.fnl"
                  "src/report/summary.fnl" "tests/textstats_tests.fnl"
                  "tasks/project_tasks.fnl" "lib/testing/test_tools.fnl"
                  "lib/testing/summary_tests.fnl" "lib/automation/prepare.fnl"
                  "vendor/testmore/compat/Test/Builder.lua"])
  (local ledger {:success true :total (# sources) :completed 0 :steps []})
  (fn describe []
    "Describe current live check records without I/O or rerunning commands. Counts are successful file checks."
    (if ledger.success
        (string.format "Checked %d of %d file(s)." ledger.completed ledger.total)
        (let [step ledger.failed
              result step.result
              failure step.failure
              status (if failure (.. failure.kind ": " failure.message)
                         result.signal (.. "signal " result.signal)
                         (.. "exit " result.code))]
          (string.format "Check stopped at %s (%s), %d of %d file(s) completed."
                         step.source status ledger.completed ledger.total))))
  (set ledger.describe describe)
  (while (and ledger.success (< ledger.completed ledger.total))
    (local source (. sources (+ ledger.completed 1)))
    (local argv [fino "--check" "--" source])
    (local (result failure)
      (process.run argv {:cwd root :stdout :inherit :stderr :inherit}))
    (local step {: source : argv :cwd root : result : failure})
    (table.insert ledger.steps step)
    (if (and result result.success)
        (set ledger.completed (+ ledger.completed 1))
        (do (set ledger.success false) (set ledger.failed step))))
  ledger)

(fn run-check [fino root ...]
  "Check exactly FINO ROOT once and raise on failure or check one summary write/flush and return the original successful live ledger. Native child status stays in its records. Unexpected errors and interruption propagate."
  (local ledger (check fino root ...))
  (assert ledger.success (ledger.describe))
  (local (written write-error) (io.stdout:write (.. (ledger.describe) "\n")))
  (when (not written)
    (error (if (= write-error nil) "check output write failed" write-error) 0))
  (local (flushed flush-error) (io.stdout:flush))
  (when (not flushed)
    (error (if (= flush-error nil) "check output flush failed" flush-error) 0))
  ledger)

(fn test-cases []
  (local textstats (require :textstats))
  ((. (require :textstats_tests) :cases) textstats.count))

(fn test [...]
  "Test exactly zero arguments using current-VM source functions and explicit cases. Return the original quiet live workspace with stats().success and captured output. Expected assertion failures are data."
  (assert (= 0 (select :# ...)) "test expects zero arguments")
  (local cases (test-cases))
  ((. (require :testing.test_tools) :check) cases))

(fn run-test [...]
  "Run exactly zero arguments using current-VM tests once. Reuse checked summary output and return the original successful workspace or raise on test failure. Unexpected errors and interruption propagate."
  (assert (= 0 (select :# ...)) "run-test expects zero arguments")
  (local cases (test-cases))
  ((. (require :testing.test_tools) :run) cases))

{: check : run-check : test : run-test}
