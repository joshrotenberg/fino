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

(defn group-by
  "Group original values by key. Each group keeps input order."
  [key-fn values]
  (let [groups {} size (rawlen values) i 1]
    (while (<= i size)
      (let [value (get values i)
            key (key-fn value)]
        (assert (not= key nil) "array.group-by callback returned nil")
        (let [group (get groups key)]
          (if group
            (table.insert group value)
            (set! (get groups key) [value]))))
      (set! i (+ i 1)))
    groups))

{:map map :filter filter :group-by group-by :sort (require "@fino/array-sort")}
