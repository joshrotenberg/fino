(defn pair []
  (unpack [7 9] 1 2))

(defn tail-if [^boolean choice]
  (if choice (pair) (error "unchosen if branch")))

{:main
 (fn [_ctx _argv]
   (let [trace []
         test (fn [^string label ^boolean value]
                (table.insert trace label)
                value)
         skipped (fn []
                   (table.insert trace "skipped body")
                   nil)
         chosen (cond (test "first" false) (test "wrong branch" false)
                      (test "second" true) (test "chosen" true)
                      (test "late" true) (test "late branch" false)
                      :else (test "fallback" false))
         fallback (cond false 1 :else 2)
         missed (table.pack (cond false (skipped)))
         expression-if (table.pack (if true (pair) (error "unchosen if branch")))
         returned-if (table.pack (tail-if true))
         skipped-when (table.pack (when false (skipped)))
         empty-when (table.pack (when true))
         iterations 0
         sum 0]
     (assert (and chosen (= (table.concat trace " ") "first second chosen")))
     (assert (= fallback 2))
     (assert (and (= missed.n 1) (= (get missed 1) nil)))
     (assert (and (= expression-if.n 1) (= (get expression-if 1) 7)))
     (assert (and (= returned-if.n 2) (= (get returned-if 1) 7) (= (get returned-if 2) 9)))
     (assert (and (= skipped-when.n 1) (= (get skipped-when 1) nil)))
     (assert (and (= empty-when.n 1) (= (get empty-when 1) nil)))
     (when nil (error "nil when branch"))
     (when 0 (set! sum 1))
     (while (< iterations 2)
       (set! iterations (+ iterations 1)))
     (doseq [value [2 3]]
       (set! sum (+ sum value)))
     (each-kv [_key value {:a 4 :b 5}]
       (assert (= (type value) "number"))
       (set! sum (+ sum value)))
     (assert (= iterations 2))
     (assert (= sum 15))
     (print "control flow passed")))}
