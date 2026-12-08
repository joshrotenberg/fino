(fn [^any syntax ^any stage ^any value]
  (let [items (if (= stage.token "(") stage.items [stage])]
    (assert (> (len items) 0) "->> expects a function at each stage")
    (table.insert items value)
    (syntax.list stage items)))
