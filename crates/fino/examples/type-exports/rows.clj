(export-type Row {:price number :quantity number})

(let [array (require "@fino/array")]
  {:totals (fn [^[Row] rows]
             (array.map
               (fn [^Row row]
                 ; Quantities are numbers, but a negative quantity is invalid here.
                 (when (< row.quantity 0)
                   (error "quantity must be non-negative"))
                 (* row.price row.quantity))
               rows))})
