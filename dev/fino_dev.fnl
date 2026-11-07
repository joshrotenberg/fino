;; Project-owned automation: importing definitions starts no processes or I/O.
(fn path-argument [value label]
  (assert (and (= :string (type value)) (> (# value) 0)
               (not (string.find value "\0" 1 true)) (utf8.len value))
          (.. label " must be a nonempty UTF-8 string without NUL"))
  value)

(fn check [cargo root ...]
  "Check formatting then strict Clippy in ROOT using explicit CARGO; inherit child output and retain live results. Stop on failure, without printing a host summary."
  (assert (= 0 (select :# ...)) "check expects exactly CARGO ROOT")
  (path-argument cargo :CARGO)
  (path-argument root :ROOT)
  (local process (require :fino.process))
  (local workspace {:success true :total 2 :completed 0 :steps []})
  (fn describe []
    "Describe current check status without executing commands or reading files."
    (if workspace.success
        (string.format "Checked %d of %d step(s)." workspace.completed workspace.total)
        (let [step workspace.failed
              result step.result
              failure step.failure
              status (if failure (.. failure.kind ": " failure.message)
                         result.signal (.. "signal " result.signal)
                         (.. "exit " result.code))]
          (string.format "Check stopped at %s (%s); %d of %d completed."
                         step.name status workspace.completed workspace.total))))
  (set workspace.describe describe)
  (local format-argv [cargo "fmt" "--check"])
  (local (format-result format-failure)
    (process.run format-argv {:cwd root :stdout :inherit :stderr :inherit}))
  (local format-step {:name :format :argv format-argv :cwd root
                      :result format-result :failure format-failure})
  (table.insert workspace.steps format-step)
  (if (and format-result format-result.success)
      (set workspace.completed 1)
      (do (set workspace.success false) (set workspace.failed format-step)))
  (when workspace.success
    (local clippy-argv [cargo "clippy" "--offline" "--locked" "--all-targets" "--" "-D" "warnings"])
    (local (result failure)
      (process.run clippy-argv {:cwd root :stdout :inherit :stderr :inherit}))
    (local step {:name :clippy :argv clippy-argv :cwd root : result : failure})
    (table.insert workspace.steps step)
    (if (and result result.success)
        (set workspace.completed 2)
        (do (set workspace.success false) (set workspace.failed step))))
  workspace)

(fn run [cargo root ...]
  "Run the project check task; print a success summary or raise on failure, returning the actual successful workspace."
  (local workspace (check cargo root ...))
  (assert workspace.success (workspace.describe))
  (print (workspace.describe))
  workspace)

(fn build [cargo root ...]
  "Build all targets in ROOT using explicit CARGO offline/locked; inherit child output and retain the original live result without a host summary."
  (assert (= 0 (select :# ...)) "build expects exactly CARGO ROOT")
  (path-argument cargo :CARGO)
  (path-argument root :ROOT)
  (local process (require :fino.process))
  (local argv [cargo "build" "--offline" "--locked" "--all-targets"])
  (local (result failure)
    (process.run argv {:cwd root :stdout :inherit :stderr :inherit}))
  (local step {:name :build : argv :cwd root : result : failure})
  (local success (and result result.success true))
  (local workspace {:success (or success false) :total 1
                    :completed (if success 1 0) :steps [step]
                    :failed (if success nil step)})
  (fn describe []
    "Describe current build status without executing commands or reading files."
    (if workspace.success
        (string.format "Built %d of %d step(s)." workspace.completed workspace.total)
        (let [failed workspace.failed
              native failed.result
              problem failed.failure
              status (if problem (.. problem.kind ": " problem.message)
                         native.signal (.. "signal " native.signal)
                         (.. "exit " native.code))]
          (string.format "Build stopped at %s (%s); %d of %d completed."
                         failed.name status workspace.completed workspace.total))))
  (set workspace.describe describe)
  workspace)

(fn run-build [cargo root ...]
  "Run the build task; print a success summary or raise on failure, returning the original successful workspace."
  (local workspace (build cargo root ...))
  (assert workspace.success (workspace.describe))
  (print (workspace.describe))
  workspace)

(fn test [cargo root ...]
  "Run tests in ROOT using explicit CARGO offline/locked; inherit child output and retain the original live result without a host summary."
  (assert (= 0 (select :# ...)) "test expects exactly CARGO ROOT")
  (path-argument cargo :CARGO)
  (path-argument root :ROOT)
  (local process (require :fino.process))
  (local argv [cargo "test" "--offline" "--locked"])
  (local (result failure)
    (process.run argv {:cwd root :stdout :inherit :stderr :inherit}))
  (local step {:name :test : argv :cwd root : result : failure})
  (local success (and result result.success true))
  (local workspace {:success (or success false) :total 1
                    :completed (if success 1 0) :steps [step]
                    :failed (if success nil step)})
  (fn describe []
    "Describe current test command status without executing commands or reading files."
    (if workspace.success
        (string.format "Tested %d of %d step(s)." workspace.completed workspace.total)
        (let [failed workspace.failed
              native failed.result
              problem failed.failure
              status (if problem (.. problem.kind ": " problem.message)
                         native.signal (.. "signal " native.signal)
                         (.. "exit " native.code))]
          (string.format "Test stopped at %s (%s); %d of %d completed."
                         failed.name status workspace.completed workspace.total))))
  (set workspace.describe describe)
  workspace)

(fn run-test [cargo root ...]
  "Run the test task; print a successful command summary or raise on failure, returning the original successful workspace."
  (local workspace (test cargo root ...))
  (assert workspace.success (workspace.describe))
  (print (workspace.describe))
  workspace)

(fn verify-rust [cargo root ...]
  "Verify Rust with serial check, test and build calls; stop on failure and retain original workspaces without a host summary. Counts are workflows, not test cases; this is not the full acceptance gate."
  (assert (= 0 (select :# ...)) "verify-rust expects exactly CARGO ROOT")
  (path-argument cargo :CARGO)
  (path-argument root :ROOT)
  (local aggregate {:success true :total 3 :completed 0 :workspaces []})
  (fn describe []
    "Describe current Rust verification and retained failure data without I/O or rerunning workflows."
    (if aggregate.success
        (string.format "Verified %d of %d Rust workflow(s)."
                       aggregate.completed aggregate.total)
        (string.format "Rust verification stopped at %s (%d of %d workflow(s) completed): %s"
                       aggregate.failed-name aggregate.completed aggregate.total
                       (aggregate.failed.describe))))
  (set aggregate.describe describe)
  (fn record [name workspace]
    (table.insert aggregate.workspaces workspace)
    (if workspace.success
        (set aggregate.completed (+ aggregate.completed 1))
        (do (set aggregate.success false)
            (set aggregate.failed workspace)
            (set aggregate.failed-name name))))
  (record :check (check cargo root))
  (when aggregate.success (record :test (test cargo root)))
  (when aggregate.success (record :build (build cargo root)))
  aggregate)

(fn run-verify-rust [cargo root ...]
  "Run serial Rust verification; print one success summary or raise on failure, returning the original aggregate. This is not the full acceptance gate."
  (local aggregate (verify-rust cargo root ...))
  (assert aggregate.success (aggregate.describe))
  (print (aggregate.describe))
  aggregate)

{: check : run : build : run-build : test : run-test : verify-rust : run-verify-rust}
