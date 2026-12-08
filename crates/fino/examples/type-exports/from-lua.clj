(let [legacy (require "./legacy-row.lua")
      report (require "./rows")
      checked-row
      (fn [^unknown value]
        (assert (= (type value) "table") "row must be a table")
        (let [^any raw-table value
              ^unknown price (rawget raw-table "price")
              ^unknown quantity (rawget raw-table "quantity")]
          (assert (= (type price) "number") "row.price must be a number")
          (assert (= (type quantity) "number") "row.quantity must be a number")
          {:price price :quantity quantity}))]
  {:main (fn [_ctx ^[string] argv]
           (let [^report.Row row (checked-row (legacy (or (get argv 1) "good")))
                 totals (report.totals [row])]
             (print (get totals 1))))})
