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

{: check : run}
