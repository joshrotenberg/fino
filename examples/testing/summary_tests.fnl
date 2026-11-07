;; Suite construction is ordinary code with an explicit function dependency.
(fn cases [count ...]
  "Construct five ordinary cases for the supplied summary.count function without running them or loading the test engine."
  (assert (and (= 0 (select :# ...)) (= :function (type count)))
          "summary_tests.cases expects exactly one count function")
  (fn empty [t]
    "Count empty input as zero bytes, lines and words."
    (local stats (count "" :empty))
    (t:ok (= stats.bytes 0) "empty bytes")
    (t:ok (= stats.lines 0) "empty lines")
    (t:ok (= stats.words 0) "empty words"))
  (fn missing-newline [t]
    "Count the final line even when its newline is absent."
    (local stats (count "one\ntwo" :missing-newline))
    (t:ok (= stats.lines 2) "missing newline still counts last line")
    (t:ok (= stats.words 2) "two words"))
  (fn trailing-newline [t]
    "Count a trailing newline without adding an extra line."
    (local stats (count "one\ntwo\n" :trailing-newline))
    (t:ok (= stats.lines 2) "trailing newline"))
  (fn unicode [t]
    "Count UTF-8 text using its byte length."
    (t:ok (= (. (count "café\n" :unicode) :bytes) 6) "UTF-8 bytes"))
  (fn invalid [t]
    "Check the expected argument error and propagate unexpected errors unchanged."
    (local (ok failure) (pcall count false :invalid))
    (when (and (not ok)
               (not (and (= :string (type failure))
                         (string.find failure "summary.count expects text" 1 true))))
      (error failure 0))
    (t:ok (not ok) "reject non-string input"))
  [{:name :empty :run empty}
   {:name :missing-newline :run missing-newline}
   {:name :trailing-newline :run trailing-newline}
   {:name :unicode :run unicode}
   {:name :invalid :run invalid}])

{: cases}
