(export-type Row {:price number :quantity number})
(export-type Rows [Row])

(defn ^number row-total [^Row row]
  (* row.price row.quantity))

{:total row-total}
