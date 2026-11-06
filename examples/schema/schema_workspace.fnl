;; Portable consumer. No host APIs, loader changes, or I/O at module import.
(local s (require :finocchio.schema))
(local c (require :finocchio.schema.contract))
(local diagnostic (require :finocchio.schema.diagnostic))

(fn capture [f ...]
  "Call explicitly; retain exact success arity or the original error value."
  (local result (table.pack (pcall f ...)))
  (if (. result 1)
      {:ok true :values (table.pack (table.unpack result 2 result.n))}
      {:ok false :report (. result 2)}))

(fn new []
  "Create an optional schema/contract example workspace; callbacks run only on explicit calls."
  (local Config (s.compile [:record {:closed true}
                            [:host [:string {:min-length 1}]]
                            [:port [:integer {:min 1 :max 65535}]]]))
  (local Lookup (s.compile [:fn [:args :string] [:returns :integer :nil]]))
  (local Run (s.compile [:fn [:args Config Lookup] [:returns :integer :nil]]))
  (local effects {:implementation 0 :callback 0})
  (local config {:host "localhost" :port 8080})
  (local run
    (c.wrap Run
      (fn [settings lookup]
        (set effects.implementation (+ effects.implementation 1))
        (local (count _) (lookup settings.host))
        (values count nil))
      {:provider :service :caller :application}))
  (local workspace {:schemas {: Config : Lookup : Run}
                    : config : effects : run : capture :schema s
                    :explain diagnostic.format
                    :labels {:args [:config :lookup] :returns [:count :unused]}})
  (fn try [scenario]
    "Run a named fixture and retain its outcome as last; prior effects remain."
    (local result
      (if (= scenario :invalid)
          (capture s.assert Config {:host "" :port "8080"})
          (= scenario :limit)
          (let [Items (s.compile [:sequence :integer] {:max-work 100})
                items []]
            (for [i 1 34] (tset items i i))
            (capture s.validate Items items))
          (= scenario :none) (capture (fn [] (values)))
          (= scenario :nil) (capture (fn [] (values nil)))
          (do
            (assert (or (= scenario :good) (= scenario :bad-config)
                        (= scenario :bad-callback) (= scenario :one-result)
                        (= scenario :extra-nil)) "unknown schema fixture")
            (capture run
              (if (= scenario :bad-config) {:host :localhost :port "8080"} config)
              (fn [_]
                (set effects.callback (+ effects.callback 1))
                (if (= scenario :bad-callback) (values 2 "wrong")
                    (= scenario :one-result) 2
                    (= scenario :extra-nil) (values 2 nil nil)
                    (values 2 nil)))))))
    (set workspace.last result)
    result)
  (set workspace.try try)
  workspace)

{: new}
