;; Ordinary project-owned functions. The optional engine loads inside check.
(fn snapshot-cases [cases]
  (assert (and (= :table (type cases)) (= nil (getmetatable cases)))
          "test_tools.check expects a nonempty dense plain cases array")
  (var count 0)
  (var maximum 0)
  (each [key _ (values next cases)]
    (assert (and (= :number (type key)) (> key 0) (= (% key 1) 0))
            "test_tools.check expects a nonempty dense plain cases array")
    (set count (+ count 1))
    (set maximum (math.max maximum key)))
  (assert (and (> count 0) (= maximum count))
          "test_tools.check expects a nonempty dense plain cases array")
  (local records [])
  (for [index 1 count]
    (local definition (rawget cases index))
    (assert (and (= :table (type definition)) (= nil (getmetatable definition)))
            "each test case must be a plain name/run record")
    (each [key _ (values next definition)]
      (assert (or (= key :name) (= key :run)) "test case fields must be name and run"))
    (local name (rawget definition :name))
    (local run (rawget definition :run))
    (assert (and (= :string (type name)) (> (# name) 0)
                 (not (string.find name "\0" 1 true)) (utf8.len name))
            "test case name must be a nonempty UTF-8 string without NUL")
    (assert (= :function (type run)) "test case run must be a function")
    (table.insert records {: name : run : definition}))
  records)

(fn check [cases ...]
  "Check exactly one explicit cases array using Test.Builder; return one live workspace with captured output and original case functions. Expected assertion failures are data, while unexpected errors propagate."
  (assert (= 0 (select :# ...)) "test_tools.check expects exactly one cases array")
  (local records (snapshot-cases cases))
  (local engine (require :Test.Builder))
  (local builder (engine.create))
  (local chunks [])
  (local writer {:write (fn [self text]
                         (table.insert chunks text)
                         self)})
  (builder:output writer)
  (builder:failure_output writer)
  (builder:todo_output writer)
  (local workspace {: builder :cases records : chunks})
  (fn stats []
    "Snapshot current live case/assertion counts and passing state without running tests or writing output."
    (var failed 0)
    (var assertions 0)
    (each [_ record (ipairs workspace.cases)]
      (when (= false record.data.is_passing) (set failed (+ failed 1)))
      (set assertions (+ assertions record.data.curr_test)))
    (local total (# workspace.cases))
    (local completed (workspace.builder:current_test))
    {: total : completed : failed : assertions
     :success (and workspace.builder.is_passing (= completed total) (= failed 0) true)})
  (fn describe []
    "Describe current live counts without rerunning cases, loading dependencies or writing output."
    (local current (stats))
    (string.format "Checked %d of %d case(s), %d failed, %d assertion(s)."
                   current.completed current.total current.failed current.assertions))
  (fn output []
    "Join the current captured engine chunks without rerunning cases or writing output."
    (table.concat workspace.chunks))
  (set workspace.stats stats)
  (set workspace.describe describe)
  (set workspace.output output)
  (each [_ record (ipairs records)]
    (builder:subtest record.name
      (fn []
        (set record.data builder.data)
        (record.run builder))))
  (builder:done_testing)
  workspace)

(fn run [cases ...]
  "Run explicit cases once; raise on failed tests, check summary write/flush and return the original successful live workspace."
  (local workspace (check cases ...))
  (local description (workspace.describe))
  (when (not (. (workspace.stats) :success)) (error description 0))
  (local (written write-error) (io.stdout:write (.. description "\n")))
  (when (not written)
    (error (if (= write-error nil) "test summary write failed" write-error) 0))
  (local (flushed flush-error) (io.stdout:flush))
  (when (not flushed)
    (error (if (= flush-error nil) "test summary flush failed" flush-error) 0))
  workspace)

{: check : run}
