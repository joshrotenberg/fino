(require-macros "./macro-tools/transform" [twice-plus])

(let [result (twice-plus 4 (math.abs "bad"))]
  {:value result})
