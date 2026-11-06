;; Ordinary Fennel: schemas are data and contracts are explicit function wrappers.
(local s (require :finocchio.schema))
(local c (require :finocchio.schema.contract))

(local Config
  (s.compile [:record {:closed true}
              [:host [:string {:min-length 1}]]
              [:port [:integer {:min 1 :max 65535}]]]))
(local Visitor (s.compile [:fn [:args :string] [:returns :boolean]]))
(local Visit (s.compile [:fn [:args Config Visitor] [:returns :integer]]))

(fn implementation [config visitor]
  (if (visitor (.. config.host ":" config.port)) 1 0))
(local visit
  (c.wrap Visit implementation {:provider :service :caller :application}))

(fn main [scenario]
  (local config {:host "localhost" :port 8080})
  (if (= scenario :config)
      (do
        ;; No copying, coercion, defaults or freezing.
        (assert (rawequal (s.assert Config config) config))
        (print (.. "config=" config.host ":" config.port)))
      (= scenario :bad-config)
      (s.assert Config {:host "" :port "8080" :debug true})
      (= scenario :limit)
      (let [Items (s.compile [:sequence :integer] {:max-work 100})
            items []]
        (for [i 1 34] (tset items i i))
        ;; A limit raises an incomplete-validation error; it is not false.
        (s.assert Items items))
      (let [accepted
            (visit config
              (fn [address]
                (print (.. "visit=" address))
                ;; Deliberately invalid in the failure demonstration.
                (if (= scenario :bad-callback) "yes" true)))]
        (print (.. "accepted=" accepted)))))

main
