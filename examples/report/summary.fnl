;; Ordinary Fennel module: importing it neither reads files nor prints a report.
;; No Fino-specific runtime calls; compiled modules use only standard Lua.
(fn count [text filename]
  "Count bytes, lines and ASCII-whitespace-separated words in text; retain its label."
  (assert (= :string (type text)) "summary.count expects text")
  (local (_ newlines) (text:gsub "\n" ""))
  (local stats {:file filename :bytes (# text)
                :lines (+ newlines (if (and (> (# text) 0)
                                           (not= "\n" (text:sub -1))) 1 0))
                :words 0})
  (each [_ (text:gmatch "%S+")]
    (set stats.words (+ stats.words 1)))
  stats)

(fn read [filename]
  "Read one small file as bytes, close it, and return its counts; no output."
  (assert (= :string (type filename)) "summary.read expects a filename")
  (local file (assert (io.open filename :rb)))
  (local (text read-error) (file:read :a))
  (local (closed close-error) (file:close))
  (assert text read-error)
  (assert closed close-error)
  (count text filename))

(fn describe-row [row]
  (string.format "%s: %d bytes, %d lines, %d words"
                 row.file row.bytes row.lines row.words))

(fn report [filenames]
  "Read explicit files in input order; return rows, editable totals and documented helpers."
  (assert (and (= :table (type filenames)) (> (# filenames) 0))
          "summary.report expects at least one filename")
  (local rows [])
  (each [_ filename (ipairs filenames)]
    (table.insert rows (read filename)))
  (local stats {:files rows
                :file (if (= 1 (# rows)) (. rows 1 :file) :TOTAL)
                :bytes 0 :lines 0 :words 0})
  (fn refresh []
    "Recompute totals from the current in-memory rows; do not reread files."
    (set stats.file (if (= 1 (# stats.files)) (. stats.files 1 :file) :TOTAL))
    (set stats.bytes 0)
    (set stats.lines 0)
    (set stats.words 0)
    (each [_ row (ipairs stats.files)]
      (set stats.bytes (+ stats.bytes row.bytes))
      (set stats.lines (+ stats.lines row.lines))
      (set stats.words (+ stats.words row.words)))
    stats)
  (fn describe []
    "Describe the current shared statistics table."
    (describe-row stats))
  (fn format []
    "Format the current rows and totals; one file keeps the single-line report."
    (if (= 1 (# stats.files)) (describe)
        (let [lines []]
          (each [_ row (ipairs stats.files)]
            (table.insert lines (describe-row row)))
          (table.insert lines (describe))
          (table.concat lines "\n"))))
  (set stats.refresh refresh)
  (set stats.describe describe)
  (set stats.format format)
  (refresh))

{: count : read : report}
