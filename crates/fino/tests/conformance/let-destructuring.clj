(let [fields (require "./row-fields")]
  {:main
   (fn [_ctx _argv]
     (let [^fields.Row row {:price 5 :quantity 4 :item-name "tea" :active false}
           reads 0
           read-row (fn []
                      (set! reads (+ reads 1))
                      row)
           {:keys [price quantity item-name active note]} (read-row)
           direct (fields.read row)]
       (assert (= reads 1) "destructuring must evaluate the row expression once")
       (assert (= price direct.price) "price differs from direct Luau access")
       (assert (= quantity direct.quantity) "quantity differs from direct Luau access")
       (assert (= item-name (get direct "item-name")) "item-name differs from direct Luau access")
       (assert (and (= active direct.active) (= active false)) "false flag was not preserved")
       (assert (and (= note direct.note) (= note nil)) "missing note was not nil")
       (print (str "row reads " reads))
       (print (str item-name " total " (* price quantity)))))})
