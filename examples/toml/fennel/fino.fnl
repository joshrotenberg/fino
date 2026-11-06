;; Queries evaluate this setup, but never require the tools/codec or read data.
{:version 1
 :paths [".."]
 :tasks {:inspect {:description "Read one TOML FILE and return an editable workspace without printing."
                   :args ["FILE"]
                   :run (fn [...]
                          "Delegate lazily to the ordinary TOML workspace function."
                          ((. (require :toml_tools) :run) ...))}}}
