(require-macros "./macro-tools/transform" [twice-plus])

(let [result (twice-plus 4)]
  {:value result})
