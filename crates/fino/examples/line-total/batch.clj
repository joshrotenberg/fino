(let [rows (require "./rows")
      line-total (require "./main")
      refresh line-total.refresh]
  {:refresh refresh
   :refresh-batch (fn [^rows.Rows batch]
                    (doseq [row batch]
                      (refresh row)))})
