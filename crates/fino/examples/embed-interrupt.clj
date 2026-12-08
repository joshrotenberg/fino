(let [types (require "@fino/io-types")
      io (require "@fino/io")]
  {:update (fn [^types.OutputContext ctx ^{:count number} state ^boolean wait]
             (when wait
               (let [remaining 1000000]
                 (io.write-line ctx "started")
                 (while (> remaining 0)
                   (set! remaining (- remaining 1)))
                 (error "host cancellation did not reach Luau")))
             (set! state.count (+ state.count 1))
             state)})
