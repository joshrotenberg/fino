(let [types (require "@fino/path-types")
      join (fn [^types.Context ctx ^string base ^string child]
             "Join two paths using the host platform's rules."
             (ctx.path.join base child))]
  {:join join})
