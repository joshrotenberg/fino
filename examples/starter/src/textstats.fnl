;; Source functions are inert on import; the report library loads during calls.
(fn path-value [value label]
  (assert (and (= :string (type value)) (> (# value) 0)
               (not (string.find value "\0" 1 true)) (utf8.len value))
          (.. label " must be a nonempty UTF-8 string without NUL"))
  value)

(fn describe-row [row]
  (fn describe []
    "Describe this original row's current fields without reading files or writing output."
    (string.format "%s: %d bytes, %d lines, %d words."
                   row.file row.bytes row.lines row.words))
  (set row.describe describe)
  row)

(fn count [text label ...]
  "Count exactly TEXT LABEL using report.summary; return its original mutable row with a live describe helper. Text is bytes and LABEL is nonempty UTF-8 without NUL."
  (assert (= 0 (select :# ...)) "textstats.count expects exactly TEXT LABEL")
  (path-value label :LABEL)
  (describe-row ((. (require :report.summary) :count) text label)))

(fn read [filename ...]
  "Read exactly one literal caller-relative FILE using report.summary; return its original mutable row and live describe helper."
  (assert (= 0 (select :# ...)) "textstats.read expects exactly FILE")
  (path-value filename :FILE)
  (describe-row ((. (require :report.summary) :read) filename)))

(fn run [filename ...]
  "Read exactly FILE once, check description write and flush, and return the original row. File paths use caller cwd; errors and interruption propagate."
  (assert (= 0 (select :# ...)) "textstats.run expects exactly FILE")
  (local row (read filename))
  (local (written write-error) (io.stdout:write (.. (row.describe) "\n")))
  (when (not written)
    (error (if (= write-error nil) "textstats output write failed" write-error) 0))
  (local (flushed flush-error) (io.stdout:flush))
  (when (not flushed)
    (error (if (= flush-error nil) "textstats output flush failed" flush-error) 0))
  row)

{: count : read : run}
