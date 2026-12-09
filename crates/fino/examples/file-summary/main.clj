(defn count-file [^string text ^string filename]
  "Count bytes, LF-delimited lines, and ASCII-whitespace-separated words."
  (let [size (len text)
        i 1
        lines 0
        words 0
        in-word false]
    (while (<= i size)
      (let [byte (string.byte text i)
            space (or (= byte 32) (and (>= byte 9) (<= byte 13)))]
        (cond (= byte 10) (set! lines (+ lines 1))
              (not space) (when (not in-word)
                            (set! words (+ words 1))))
        (set! in-word (not space))
        (set! i (+ i 1))))
    (when (> size 0)
      (cond (= (string.sub text -1) "\n") nil
            :else (set! lines (+ lines 1))))
    {:file filename :bytes size :lines lines :words words}))

(let [fs (require "@fino/fs")
      path (require "@fino/path")
      io (require "@fino/io")
      csv (require "@fino/csv")
      fs-types (require "@fino/fs-types")
      types (require "./types")
      describe-row (fn [^types.Row row]
                     (string.format "%s: %d bytes, %d lines, %d words"
                                    row.file row.bytes row.lines row.words))
      make-describe (fn [^types.Row stats]
                      (fn [] (describe-row stats)))
      report
      (fn [^fs-types.Context ctx ^types.Paths filenames]
        "Read all files and return their editable report."
        (let [^types.Rows rows []]
          (doseq [filename filenames]
            (table.insert rows (count-file (ctx.fs.read filename) filename)))
          (let [stats {:files rows :file "TOTAL" :bytes 0 :lines 0 :words 0}
                refresh
                (fn []
                  "Recompute totals from the workspace rows in memory."
                  (set! stats.file (if (= (len stats.files) 1)
                                     (:file (get stats.files 1))
                                     "TOTAL"))
                  (set! stats.bytes 0)
                  (set! stats.lines 0)
                  (set! stats.words 0)
                  (doseq [row stats.files]
                    (set! stats.bytes (+ stats.bytes row.bytes))
                    (set! stats.lines (+ stats.lines row.lines))
                    (set! stats.words (+ stats.words row.words)))
                  stats)]
            (set! stats.refresh refresh)
            (set! stats.describe (make-describe stats))
            (set! stats.format
                  (fn []
                    (if (= (len stats.files) 1)
                      (describe-row stats)
                      (let [lines []]
                        (doseq [row stats.files]
                          (table.insert lines (describe-row row)))
                        (table.insert lines (describe-row stats))
                        (table.concat lines "\n")))))
            (refresh))))
      print-report
      (fn [^types.ReportContext ctx ^types.Paths filenames]
        (let [workspace (report ctx filenames)]
          (io.write-line ctx (workspace.format))
          workspace))
      csv-row
      (fn [^string label ^types.Row row]
        [label (tostring row.bytes) (tostring row.lines) (tostring row.words)])
      write-csv
      (fn [^types.CsvReportContext ctx ^types.Paths filenames]
        (let [workspace (report ctx filenames)
              ^csv.Rows rows [["file" "bytes" "lines" "words"]]]
          (doseq [row workspace.files]
            (table.insert rows (csv-row row.file row)))
          (table.insert rows (csv-row "TOTAL" workspace))
          (io.write ctx (csv.encode rows))
          workspace))
      files-task (fn [^types.ReportContext ctx ^types.Paths argv]
                   (assert (> (len argv) 0) "Usage: fino task SCRIPT report FILE [FILE ...]")
                   (print-report ctx argv))
      glob-task (fn [^types.GlobReportContext ctx ^types.Paths argv]
                  (assert (= (len argv) 2) "Usage: fino task SCRIPT glob DIRECTORY PATTERN")
                  (print-report ctx (fs.glob ctx (get argv 1) (get argv 2))))
      csv-task (fn [^types.CsvGlobContext ctx ^types.Paths argv]
                 (assert (= (len argv) 2) "Usage: fino task SCRIPT csv DIRECTORY PATTERN")
                 (write-csv ctx (fs.glob ctx (get argv 1) (get argv 2))))
      main (fn [^types.Context ctx ^types.Paths argv]
             (assert (= (len argv) 1) "Usage: fino SCRIPT DIRECTORY")
             (let [directory (get argv 1)
                   ^types.Paths filenames []]
               (doseq [entry (fs.list ctx directory)]
                 (when (= entry.kind "file")
                   (table.insert filenames (path.join ctx directory entry.name))))
               (print-report ctx filenames)))]
  {:main main :tasks {:report files-task :glob glob-task :csv csv-task} :report report :count count-file
   :print-report print-report :write-csv write-csv
   :workspace-methods {:describe make-describe}})
