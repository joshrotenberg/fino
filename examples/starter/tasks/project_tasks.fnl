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

(fn join-root [root relative]
  (.. root (if (= root "/") "" "/") relative))

(fn copy-failure [operation path message code]
  {: operation : path : message : code})

(fn copy-file [source output]
  ;; The source is closed before opening the destination. Each handle has one owner.
  (local (input open-error open-code) (io.open source :rb))
  (if (not input) (values nil (copy-failure :open source open-error open-code))
      (do
        (local (read-ok text read-error read-code) (pcall (fn [] (input:read :a))))
        (local (close-ok closed close-error close-code) (pcall (fn [] (input:close))))
        (when (not read-ok) (error text 0))
        (when (not close-ok) (error closed 0))
        (if (not text)
            (let [failure (copy-failure :read source read-error read-code)]
              (when (not closed)
                (set failure.close-failure (copy-failure :close source close-error close-code)))
              (values nil failure))
            (not closed) (values nil (copy-failure :close source close-error close-code))
            (let [(destination output-error output-code) (io.open output :wb)]
              (if (not destination)
                  (values nil (copy-failure :open output output-error output-code))
                  (do
                    (local (write-ok written write-error write-code)
                           (pcall (fn [] (destination:write text))))
                    (local (closed-ok finished finish-error finish-code)
                           (pcall (fn [] (destination:close))))
                    (when (not write-ok) (error written 0))
                    (when (not closed-ok) (error finished 0))
                    (if (not written)
                        (let [failure (copy-failure :write output write-error write-code)]
                          (when (not finished)
                            (set failure.close-failure (copy-failure :close output finish-error finish-code)))
                          (values nil failure))
                        (not finished) (values nil (copy-failure :close output finish-error finish-code))
                        (values true nil)))))))))

(fn build [fino root ...]
  "Build exactly FINO ROOT with explicit directory preparation, three compiles and five notice copies. Return a quiet mutable nine-operation ledger with original results and stop on failure. Parent I/O joins ROOT once, while child paths stay ROOT-relative with cwd ROOT and EOF stdin."
  (assert (= 0 (select :# ...)) "build expects exactly FINO ROOT")
  (path-argument fino :FINO)
  (path-argument root :ROOT)
  (local ledger {:success true :total 9 :completed 0 :steps []})
  (fn describe []
    "Describe current live build records without I/O or rerunning operations. Counts are preparation, compile and copy operations."
    (if ledger.success
        (string.format "Built %d of %d operation(s)." ledger.completed ledger.total)
        (let [step ledger.failed
              detail (if (= step.kind :prepare) (step.workspace.describe)
                         (= step.kind :copy)
                         (string.format "%s %s (%s)" step.failure.operation
                                        step.failure.path step.failure.message)
                         (let [result step.result failure step.failure]
                           (if failure (.. failure.kind ": " failure.message)
                               result.signal (.. "signal " result.signal)
                               (.. "exit " result.code))))]
          (string.format "Build stopped at %s (%s), %d of %d operation(s) completed."
                         (or step.source step.kind) detail ledger.completed ledger.total))))
  (set ledger.describe describe)
  (fn record [step success]
    (table.insert ledger.steps step)
    (if success (set ledger.completed (+ ledger.completed 1))
        (do (set ledger.success false) (set ledger.failed step))))
  (local prepared ((. (require :automation.prepare) :directories)
                   (join-root root "target/textstats/report")
                   (join-root root "target/textstats/notices")))
  (record {:kind :prepare :workspace prepared} prepared.success)
  (when ledger.success
    (local process (require :fino.process))
    (each [_ pair (ipairs [["src/main.fnl" "target/textstats/main.lua"]
                           ["src/textstats.fnl" "target/textstats/textstats.lua"]
                           ["src/report/summary.fnl" "target/textstats/report/summary.lua"]])]
      (when ledger.success
        (local (source output) (values (. pair 1) (. pair 2)))
        (local argv [fino "--compile" "--output" output "--" source])
        (local (result failure) (process.run argv {:cwd root :stdout :inherit :stderr :inherit}))
        (record {:kind :compile : source : output : argv :cwd root : result : failure}
                (and result result.success)))))
  (each [_ pair (ipairs [["NOTICE.md" "NOTICE.md"]
                         ["notices/FENNEL-LICENSE" "FENNEL-LICENSE"]
                         ["notices/ARGPARSE-LICENSE" "ARGPARSE-LICENSE"]
                         ["notices/LUNAJSON-LICENSE" "LUNAJSON-LICENSE"]
                         ["notices/TINYTOML-LICENSE" "TINYTOML-LICENSE"]])]
    (when ledger.success
      (local source (join-root root (. pair 1)))
      (local output (join-root root (.. "target/textstats/notices/" (. pair 2))))
      (local (result failure) (copy-file source output))
      (record {:kind :copy : source : output : result : failure} result)))
  ledger)

(fn run-build [fino root ...]
  "Build exactly FINO ROOT once. Raise on expected failure or check one summary write/flush and return the original successful live ledger. Native interruption and unexpected errors retain identity and prior effects."
  (local ledger (build fino root ...))
  (assert ledger.success (ledger.describe))
  (local (written write-error) (io.stdout:write (.. (ledger.describe) "\n")))
  (when (not written)
    (error (if (= write-error nil) "build output write failed" write-error) 0))
  (local (flushed flush-error) (io.stdout:flush))
  (when (not flushed)
    (error (if (= flush-error nil) "build output flush failed" flush-error) 0))
  ledger)

(fn verify [fino root ...]
  "Verify exactly FINO ROOT through lexical check, current-VM test and build calls. ROOT selects filesystem targets, while tests use this VM's source functions and caches. Return original workspaces in a quiet mutable aggregate, stopping on failure."
  (assert (= 0 (select :# ...)) "verify expects exactly FINO ROOT")
  (path-argument fino :FINO)
  (path-argument root :ROOT)
  (local aggregate {:success true :total 3 :completed 0 :workspaces []
                    : fino : root :test-scope :current-vm :test-function test})
  (fn describe []
    "Describe current workflow results, command ROOT and owning-VM test scope without I/O or rerunning work."
    (if aggregate.success
        (string.format "Verified %d of %d workflow(s) for ROOT %s with %s tests."
                       aggregate.completed aggregate.total aggregate.root aggregate.test-scope)
        (string.format "Verification stopped at %s for ROOT %s with %s tests (%d of %d workflow(s) completed). %s"
                       aggregate.failed-name aggregate.root aggregate.test-scope
                       aggregate.completed aggregate.total (aggregate.failed.describe))))
  (set aggregate.describe describe)
  (fn record [name workspace success]
    (table.insert aggregate.workspaces workspace)
    (if success (set aggregate.completed (+ aggregate.completed 1))
        (do (set aggregate.success false)
            (set aggregate.failed workspace)
            (set aggregate.failed-name name))))
  (local checked (check fino root))
  (record :check checked checked.success)
  (when aggregate.success
    (local tested (test))
    (record :test tested (. (tested.stats) :success)))
  (when aggregate.success
    (local built (build fino root))
    (record :build built built.success))
  aggregate)

(fn run-verify [fino root ...]
  "Verify exactly FINO ROOT once and return the original successful aggregate after one checked summary, or raise on failure. Summary identifies command ROOT and current-VM tests. Unexpected errors and interruption propagate with prior effects."
  (local aggregate (verify fino root ...))
  (assert aggregate.success (aggregate.describe))
  (local (written write-error) (io.stdout:write (.. (aggregate.describe) "\n")))
  (when (not written)
    (error (if (= write-error nil) "verify output write failed" write-error) 0))
  (local (flushed flush-error) (io.stdout:flush))
  (when (not flushed)
    (error (if (= flush-error nil) "verify output flush failed" flush-error) 0))
  aggregate)

{: check : run-check : test : run-test : build : run-build : verify : run-verify}
