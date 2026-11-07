;; Import defines metadata-bearing functions; execution owns optional imports.
(fn test [...]
  "Run the summary suite with zero arguments; check output, raise test failures and return the original successful live workspace."
  (assert (= 0 (select :# ...)) "test task expects no arguments")
  (local tools (require :testing.test_tools))
  (local suite (require :testing.summary_tests))
  (local summary (require :report.summary))
  (tools.run (suite.cases summary.count)))

{: test}
