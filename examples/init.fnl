;; Run with: cargo run -- --no-init --init examples/init.fnl
(repl.use (require :examples.tools))

(fn twice [x]
  "Double a number. Available to help and completion in this REPL."
  (* x 2))

(macro unless [test ...]
  `(if (not ,test) (do ,...)))
