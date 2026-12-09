(require-macros "./macro-tools/transform" [twice-plus])

{:main
 (fn [_ctx _argv]
   (let [tmp 11
         tmp__1 9
         reads 0
         read (fn [^number value]
                (set! reads (+ reads 1))
                value)
         sum (twice-plus (read 4) (+ tmp tmp__1))
         nested (twice-plus (twice-plus (read 3) tmp__1) tmp)]
     (assert (= sum 28) "the macro captured a caller binding")
     (assert (= nested 41) "nested expansion changed the sum")
     (assert (= reads 2) "the macro evaluated an input more than once")
     (print (str "hygienic sums " sum " " nested ", reads " reads))))}
