(let [types (require "@fino/env-types")
      lookup (fn [^types.Context ctx ^string name]
               "Return an environment value or nil if the name is absent."
               (ctx.env.get name))]
  {:get lookup})
