(require-macros "./flow.clj" [->>])

(let [rows (require "./rows")
      host (require "./host")
      refresh (fn [^rows.Row row]
                (->> row (rows.discount 10)))]
  {:refresh refresh
   :tasks {:echo-args (fn [_ctx ^host.Args argv]
                        (print (table.concat argv "|")))
           :exit-code (fn [^host.Context ctx ^host.Args argv]
                        (let [result (ctx.process.run argv {:cwd "."})]
                          (print result.status)))}
   :main (fn [_ctx ^host.Args argv]
           (let [row (refresh {:label (or (get argv 1) "tea")
                               :price 5 :quantity 4 :total 0})]
             (print (string.format "%s %.2f" row.label row.total))
             row))})
