;; Return the first and last positions of the match as separate Luau values.
(defn positions []
  (string.find "green tea" "tea"))

;; Preserve two absent results by carrying the explicit count through unpack.
(defn missing-values []
  (let [missing (table.pack nil nil)]
    (unpack missing 1 missing.n)))

{:main
 (fn [_ctx _argv]
   (let [row {:label "tea" :price 5 :quantity 4 :note (string.match "tea: sale" "sale")}
         rows [row {:label "coffee" :price 8 :quantity 3}]
         reads 0
         read-rows (fn []
                     (set! reads (+ reads 1))
                     (unpack rows))
         {:keys [price quantity]} (read-rows)
         start (positions)
         packed (table.pack 0 (positions))
         first-only (table.pack (positions) 0)
         indices [0 (positions)]
         first-index [(positions) 0]
         missing (table.pack (missing-values))
         trailing (table.pack 0 (missing-values))]
     (assert (rawequal (get rows 1) row))
     (assert (= row.note "sale"))
     (set! row.note nil)
     (assert (= (rawget row "note") nil))
     (assert (and (= reads 1) (= (* price quantity) 20)))
     (assert (= start 7))
     (assert (and (= packed.n 3) (= (get packed 1) 0)
                  (= (get packed 2) 7) (= (get packed 3) 9)))
     (assert (and (= first-only.n 2) (= (get first-only 1) 7) (= (get first-only 2) 0)))
     (assert (and (= (len indices) 3) (= (get indices 1) 0)
                  (= (get indices 2) 7) (= (get indices 3) 9)))
     (assert (and (= (len first-index) 2) (= (get first-index 1) 7) (= (get first-index 2) 0)))
     (assert (and (= missing.n 2) (= (get missing 1) nil) (= (get missing 2) nil)))
     (assert (and (= trailing.n 3) (= (get trailing 1) 0)
                  (= (get trailing 2) nil) (= (get trailing 3) nil)))
     (print (string.format "%s total %d" row.label (* price quantity)))
     (print (str "match " (get indices 2) ".." (get indices 3)))
     (print (string.format "packed nils %d" missing.n))))}
