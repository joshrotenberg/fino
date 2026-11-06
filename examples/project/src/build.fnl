;; Local compiler consumer; requiring this module performs no process or file I/O.
(fn path-argument [value label]
  (assert (and (= :string (type value)) (> (# value) 0)
               (not (string.find value "\0" 1 true)) (utf8.len value))
          (.. label " must be a nonempty UTF-8 string without NUL"))
  value)

(fn compile [executable ...]
  "Compile SOURCE OUTPUT pairs in order with explicit FINO; retain process results and stop on first failure. No printing or retries."
  (path-argument executable :FINO)
  (local n (select :# ...))
  (assert (and (> n 0) (= 0 (% n 2)))
          "compile needs FINO SOURCE OUTPUT [SOURCE OUTPUT]...")
  (local arguments [...])
  ;; Validate the whole request before starting even the first compiler.
  (for [index 1 n]
    (path-argument (. arguments index) (if (= 1 (% index 2)) :SOURCE :OUTPUT))
    (when (= 0 (% index 2))
      (assert (not= "-" (. arguments index)) "OUTPUT must be a named file, not -")))
  (local process (require :fino.process))
  (local workspace {:success true :total (math.floor (/ n 2)) :completed 0 :steps []})
  (fn describe []
    "Describe this build's current status and captured failure text without running commands."
    (if workspace.success
        (string.format "Compiled %d of %d file(s)." workspace.completed workspace.total)
        (let [step workspace.failed
              result step.result
              failure step.failure
              status (if failure (.. failure.kind ": " failure.message)
                         result.signal (.. "signal " result.signal)
                         (.. "exit " result.code))
              diagnostic (if failure (and failure.partial failure.partial.stderr) result.stderr)]
          (.. (string.format "Compile stopped at %s -> %s (%s); %d of %d completed."
                             step.source step.output status workspace.completed workspace.total)
              (if (and diagnostic (> (# diagnostic) 0)) (.. "\n" diagnostic) "")))))
  (set workspace.describe describe)
  (var index 1)
  (while (and workspace.success (<= index n))
    (local source (. arguments index))
    (local output (. arguments (+ index 1)))
    ;; -- protects a source beginning with -. --compile already validates its
    ;; emitted Lua; a separate --check would execute compile-time code twice.
    (local argv [executable "--compile" "--output" output "--" source])
    (local (result failure) (process.run argv))
    (local step {: source : output : argv : result : failure})
    (table.insert workspace.steps step)
    (if (and result result.success)
        (set workspace.completed (+ workspace.completed 1))
        (do (set workspace.success false) (set workspace.failed step)))
    (set index (+ index 2)))
  workspace)

(fn run [executable ...]
  "Compile explicit FINO SOURCE OUTPUT pairs as a task; print a summary or raise on failure, retaining prior artifacts."
  (local workspace (compile executable ...))
  (assert workspace.success (workspace.describe))
  (print (workspace.describe))
  workspace)

{: compile : run}
