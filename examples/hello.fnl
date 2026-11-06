(local repl (require :repl))
(repl.use (require :tools))
(print (_G.greet (or (. arg 1) :world)))
