;; Queries evaluate setup without importing task code or the optional engine.
{:version 1
 :paths ["../.." "../../../vendor/testmore/compat"]
 :tasks {:test {:description "Run the summary suite with checked output, return its live workspace on success and fail on test errors."
                :args []
                :run (fn test [...]
                       "Run zero arguments through the ordinary test task and return its original successful live workspace."
                       (assert (= 0 (select :# ...)) "test task expects no arguments")
                       ((. (require :testing.tasks) :test) ...))}}}
