;; Positions refer to the original call, including its head at position 1.
(defn lower-when [^number size]
  (if (< size 2)
    (unpack [nil nil "conditional needs a test"] 1 3)
    (let [^any reply [2 3]]
      (unpack reply 1 2))))

;; Return a flat list of test/body pairs and an optional fallback.
;; For an invalid call return nil, the diagnostic's source form, and its message.
(defn lower-cond [^number size ^any token-at]
  (if (or (<= size 1) (= (% size 2) 0))
    (unpack [nil nil "cond expects test/expression pairs"] 1 3)
    (let [branches []
          fallback nil
          misplaced nil
          index 2]
      (while (and (<= index size) (not misplaced))
        (let [body (+ index 1)]
          (if (= (token-at index) ":else")
            (if (= body size)
              (set! fallback body)
              (set! misplaced index))
            (table.insert branches [index body]))
          (set! index (+ index 2))))
      (if misplaced
        (let [^any reply [nil misplaced ":else must come last"]]
          (unpack reply 1 3))
        (let [^any reply [branches fallback]]
          (unpack reply 1 2))))))

{:when lower-when :cond lower-cond}
