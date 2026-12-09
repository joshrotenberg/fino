(fn [syntax call value addend]
  (let [fresh (syntax.gensym call "tmp")
        bindings (syntax.vector call [fresh value])
        body (syntax.list call [(syntax.symbol call "+") fresh fresh addend])]
    (syntax.list call [(syntax.symbol call "let") bindings body])))
