(require-macros "../../examples/line-total/flow.clj" [->>])

(defn run [pipeline]
  (let [events []
        observe (fn [^string label ^number value]
                  (table.insert events label)
                  value)
        subtract (fn [^number amount ^number value]
                   (observe "subtract" (- value amount)))
        double (fn [^number value]
                 (observe "double" (* value 2)))
        scale (fn [^number factor ^number offset ^number value]
                (observe "scale" (+ offset (* factor value))))
        value (pipeline observe subtract double scale)]
    {:value value :trace (table.concat events " ")}))

{:main
 (fn [_ctx _argv]
   (let [threaded (run (fn [observe subtract double scale]
                        (->> (observe "input" 10)
                             (subtract (observe "inner-arg" 2))
                             double
                             (scale (observe "outer-first" 3)
                                    (observe "outer-second" 1)))))
         handwritten (run (fn [observe subtract double scale]
                            (scale (observe "outer-first" 3)
                                   (observe "outer-second" 1)
                                   (double (subtract (observe "inner-arg" 2)
                                                     (observe "input" 10))))))
         expected "outer-first outer-second inner-arg input subtract double scale"]
     (assert (= handwritten.trace expected) "unexpected order in the handwritten call")
     (assert (= handwritten.value 49) "unexpected result in the handwritten call")
     (assert (= threaded.trace handwritten.trace) "thread-last effect order differs from hand expansion")
     (assert (= threaded.value handwritten.value) "thread-last result differs from hand expansion")
     (print threaded.trace)
     (print threaded.value)))}
