(defn map
  "Apply a function to each value in order and return a fresh dense array."
  [f values]
  (let [result [] size (rawlen values) i 1]
    (while (<= i size)
      (let [mapped (f (get values i))]
        (assert (not= mapped nil) "array.map callback returned nil")
        (table.insert result mapped))
      (set! i (+ i 1)))
    result))

(defn filter
  "Return a fresh dense array of the original values that pass a predicate."
  [pred values]
  (let [result [] size (rawlen values) i 1]
    (while (<= i size)
      (let [value (get values i)]
        (when (pred value)
          (table.insert result value)))
      (set! i (+ i 1)))
    result))

{:map map :filter filter}
