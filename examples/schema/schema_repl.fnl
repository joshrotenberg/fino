;; Explicit optional host adapter. Never installed by importing the schema library.
(local s (require :finocchio.schema))
(local diagnostic (require :finocchio.schema.diagnostic))
(local fennel (require :fennel))
(local known (setmetatable {} {:__mode :k}))
(local extension
  {:name :example.finocchio-schema
   :inspectors [{:name "Schema"
                 :test (fn [value] (not= nil (rawget known value)))
                 :inspect (fn [value] (fennel.view (s.form value)))}]})

(fn install [workspace]
  "Describe known schema handles and the wrapped function using public library APIs."
  (each [_ handle (pairs workspace.schemas)] (tset known handle true))
  (repl.doc workspace.run
    {:args [:config :lookup]
     :doc "Check Config and Lookup contracts. Return integer and nil; callback effects are not rolled back."})
  (repl.use extension)
  ;; An explicit presenter for caught reports: never intercept arbitrary errors.
  (fn report-text [report]
    "Format a recognized schema report with config/lookup labels; unknown errors return nil."
    (diagnostic.format report workspace.labels))
  (set workspace.error-text report-text)
  workspace)

install
