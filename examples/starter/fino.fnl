;; Trusted setup captures canonical config context. Optional imports stay in bodies.
(local parent (assert (string.match (. arg 0) "^(.*)/[^/]+$")
                      "expected a starter config filename with a parent"))
(local default-root (if (= parent "") "/" parent))
(local default-fino "fino")

;; Keep this guard aligned with project_tasks. Setup must validate before imports.
(fn path-argument [value label]
  (assert (and (= :string (type value)) (> (# value) 0)
               (not (string.find value "\0" 1 true)) (utf8.len value))
          (.. label " must be a nonempty UTF-8 string without NUL"))
  value)

(fn arguments [...]
  (local n (select :# ...))
  (assert (<= n 2) "expected [FINO] [ROOT]. ROOT requires FINO")
  (local fino (if (> n 0) (select 1 ...) default-fino))
  (local root (if (> n 1) (select 2 ...) default-root))
  (path-argument fino :FINO)
  (path-argument root :ROOT)
  (values fino root))

(fn run [filename ...]
  "Read exactly FILE relative to caller cwd and return the original editable row after checked output. Optional modules load only during execution."
  (assert (= 0 (select :# ...)) "run expects exactly FILE")
  (path-argument filename :FILE)
  ((. (require :textstats) :run) filename))

(fn check [...]
  "Check ten explicit files with [FINO] [ROOT] defaults. ROOT requires FINO. FINO paths resolve in child ROOT, bare names use child PATH. Use an absolute FINO for reproducible copies. Return the original live ledger after checked output."
  (local (fino root) (arguments ...))
  ((. (require :project_tasks) :run-check) fino root))

(fn test [...]
  "Run exactly zero arguments using current-VM tests with lazy optional imports. Return the original live workspace after checked output or raise on test failure. Source functions belong to this VM."
  (assert (= 0 (select :# ...)) "test expects zero arguments")
  ((. (require :project_tasks) :run-test)))

(fn build [...]
  "Build with [FINO] [ROOT] defaults and return the original successful live ledger after checked output, or raise on failure. ROOT requires FINO. Tool paths containing separators resolve in child ROOT, bare names use child PATH. Use an absolute FINO for reproducible copies."
  (local (fino root) (arguments ...))
  ((. (require :project_tasks) :run-build) fino root))

(fn verify [...]
  "Verify with [FINO] [ROOT] defaults and return the original successful aggregate after checked output, or raise on failure. ROOT selects filesystem check/build targets. Tests use current-VM source functions and caches even when ROOT is overridden. ROOT requires FINO. Tool paths containing separators resolve in child ROOT, bare names use child PATH. Use an absolute FINO for reproducible copies."
  (local (fino root) (arguments ...))
  ((. (require :project_tasks) :run-verify) fino root))

{:version 1 :paths ["src" "tests" "tasks" "lib" "vendor/testmore/compat"]
 :tasks {:run {:run run :args ["FILE"]
               :description "Read one literal FILE using caller cwd and return the original editable row."}
         :check {:run check :args ["[FINO]" "[ROOT]"]
                 :description "Check ten files with fino/config root defaults. ROOT requires FINO. FINO paths use child ROOT, bare names child PATH. Use absolute FINO for reproducible copies."}
         :test {:run test :args []
                :description "Run current-VM tests with zero arguments. Check summary output and return the original successful workspace or raise on test failure."}
         :build {:run build :args ["[FINO]" "[ROOT]"]
                 :description "Build with fino/config root defaults. Return the original successful ledger after checked output or raise on failure. ROOT requires FINO. Tool paths containing separators use child ROOT. Bare names use child PATH. Use absolute FINO for reproducible copies."}
         :verify {:run verify :args ["[FINO]" "[ROOT]"]
                  :description "Verify check/test/build with fino/config root defaults. ROOT selects filesystem check/build targets. Tests use current-VM source functions and caches even when ROOT is overridden. Return the original successful aggregate after checked output or raise on failure. ROOT requires FINO. Tool paths containing separators use child ROOT, bare names child PATH. Use absolute FINO for reproducible copies."}}}
