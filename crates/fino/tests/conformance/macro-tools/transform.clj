{:twice-plus
 (fn [syntax call]
   (let [parts call.items]
     (assert (= (len parts) 3) "twice-plus expects a value and an addend")
     (let [build (require "./helper")]
       (build syntax call (get parts 2) (get parts 3)))))}
