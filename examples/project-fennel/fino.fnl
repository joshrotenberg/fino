;; Executable setup: queries evaluate this file, but do not invoke these bodies.
;; Modules and optional tools are required only when the selected task runs.
{:version 1
 :paths ["src" "../../dev"]
 :tasks {:hello {:description "Return a greeting workspace."
                 :args ["NAME"]
                 :run (fn [...]
                        "Delegate to the reusable ordinary greeting function."
                        ((. (require :greeter) :hello) ...))}
         :check {:description "Check formatting then strict Clippy; stop on failure."
                 :args ["CARGO" "ROOT"]
                 :run (fn [...]
                        "Delegate lazily to Fino's ordinary development check."
                        ((. (require :fino_dev) :run) ...))}}}
