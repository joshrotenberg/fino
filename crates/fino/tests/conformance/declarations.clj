(let [records (require "./declarations-module")
      consumer (require "./declarations-luau")]
  {:main
   (fn [_ctx _argv]
     (let [^records.Row row {:price 7 :quantity 3}
           ^records.Rows rows [row]
           ^number total (records.total row)
           ^any runtime-exports records]
       (assert (= total 21))
       (assert (= (consumer.total rows) total))
       (assert (rawequal records (require "./declarations-module")))
       (each-kv [key _value runtime-exports]
         (assert (= key "total") "unexpected runtime export"))
       (print "typed module total 21")))})
