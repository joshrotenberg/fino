(defn thread-last [^any syntax ^any call]
  (let [append-stage (require "./append-stage")
        forms call.items
        value (get forms 2)
        i 3]
    (assert (>= (len forms) 2) "->> expects an input")
    (while (<= i (len forms))
      (set! value (append-stage syntax (get forms i) value))
      (set! i (+ i 1)))
    value))

(rawset {} "->>" thread-last)
