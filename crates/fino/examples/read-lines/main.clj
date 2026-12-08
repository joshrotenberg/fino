(let [fs (require "@fino/fs")
      types (require "@fino/fs-types")
      read-input (fn [^types.Context ctx ^string path]
                   (fs.read-lines ctx path))]
  {:read-input read-input
   :read-lines fs.read-lines
   :main (fn [^types.Context ctx argv]
           (let [lines (read-input ctx (assert (get argv 1) "expected a file path"))]
             (print (table.concat lines "|"))
             lines))})
