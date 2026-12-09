(defn values []
  (unpack [7 nil 9 nil] 1 4))

(defn forwarded []
  (do (values)))

{:main
 (fn [_ctx _argv]
   (let [first (values)
         nonfinal (table.pack (values) 0)
         final (table.pack 0 (values))
         forwarded-values (table.pack (forwarded))
         vector-nonfinal [(values) 0]
         vector-final [0 (values)]
         record {:first (values)}]
     (assert (= first 7) "a single binding takes the first result")
     (assert (= record.first 7) "a record field takes the first result")
     (assert (and (= nonfinal.n 2) (= (get nonfinal 1) 7) (= (get nonfinal 2) 0))
             "a nonfinal argument takes the first result")
     (assert (and (= final.n 5) (= (get final 1) 0) (= (get final 2) 7)
                  (= (get final 3) nil) (= (get final 4) 9) (= (get final 5) nil))
             "a final argument expands and keeps trailing nils")
     (assert (and (= forwarded-values.n 4) (= (get forwarded-values 1) 7)
                  (= (get forwarded-values 2) nil) (= (get forwarded-values 3) 9)
                  (= (get forwarded-values 4) nil))
             "the final call in a function body forwards all results")
     (assert (and (= (get vector-nonfinal 1) 7) (= (get vector-nonfinal 2) 0)
                  (= (get vector-nonfinal 3) nil))
             "a nonfinal vector element takes the first result")
     (assert (and (= (get vector-final 1) 0) (= (get vector-final 2) 7)
                  (= (get vector-final 3) nil) (= (get vector-final 4) 9))
             "a final vector element expands")
     (print "multiple returns passed")))}
