;; T3-A context proof only, not the development facade or its task API.
;; This local Unix checkout layout is CHECKOUT/dev/fennel/fino.fnl.
(local setup-arg arg)
(local config-file (. arg 0))
(local checkout-root
  (assert (string.match config-file "^(.*)/[^/]+/[^/]+/[^/]+$")
          "expected the nested development config layout"))
(local state {:config config-file :root checkout-root :calls 0})
(assert (and (= 0 (# arg)) (= nil arg.n) (= 0 (select :# ...))))
(fn context [...]
  "Return original captured config context after task argv replaces global arg."
  (set state.calls (+ state.calls 1))
  (print :CONTEXT state.config state.root (. arg 0) ...)
  (values state context setup-arg arg nil false nil ...))
{:version 1 :paths [".."]
 :tasks {:context {:description "Inspect the captured development config context."
                   :args ["ARG..."] :run context}
         :optional {:description "A deliberately unavailable lazy dependency."
                    :run (fn [] (require :fino_dev))}}}
