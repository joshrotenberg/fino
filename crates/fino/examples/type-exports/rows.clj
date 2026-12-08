(export-type Row {:price number :quantity number})

(let [array (require "@fino/array")]
  {:totals (fn [^[Row] rows]
             (array.map (fn [^Row row] (* row.price row.quantity)) rows))})
