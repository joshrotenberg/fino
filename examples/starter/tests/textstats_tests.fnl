;; Ordinary cases capture the supplied function; construction executes no tests.
(fn cases [count ...]
  "Construct seven ordinary cases for textstats.count, reusing the five summary cases and adding live-description/binary-label checks. Optional dependencies load only after validation."
  (assert (and (= 0 (select :# ...)) (= :function (type count)))
          "textstats_tests.cases expects exactly one count function")
  (local selected ((. (require :testing.summary_tests) :cases) count))
  (fn editable-description [t]
    "Retain the describe function while editing its original row."
    (local row (count "one\n" :before))
    (local describe row.describe)
    (set row.file :after)
    (set row.words 7)
    (t:ok (= (describe) "after: 4 bytes, 1 lines, 7 words.") "describe sees current fields")
    (t:ok (= describe row.describe) "original helper identity"))
  (fn binary-label [t]
    "Count binary bytes and keep a literal option-shaped Unicode label."
    (local row (count "a\0 b" "--help café"))
    (t:ok (and (= row.bytes 4) (= row.lines 1) (= row.words 2)) "binary bytes and whitespace")
    (t:ok (= row.file "--help café") "literal label"))
  (table.insert selected {:name :editable-description :run editable-description})
  (table.insert selected {:name :binary-label :run binary-label})
  selected)

{: cases}
