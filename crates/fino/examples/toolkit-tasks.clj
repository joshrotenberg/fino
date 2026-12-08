(let [fs (require "@fino/fs")
      fs-types (require "@fino/fs-types")
      path (require "@fino/path")
      array (require "@fino/array")
      io (require "@fino/io")
      io-types (require "@fino/io-types")
      json (require "@fino/json")
      file-summary (require "./file-summary/main")
      types (require "./file-summary/types")
      files
      (fn [^types.Context ctx ^types.Paths argv]
        "List the immediate regular files in one directory."
        (assert (= (len argv) 1) "files expects one directory")
        (let [directory (get argv 1)
              entries (fs.list ctx directory)
              regular (array.filter (fn [^fs-types.Entry entry] (= entry.kind "file")) entries)]
          (json.array
            (array.map (fn [^fs-types.Entry entry] (path.join ctx directory entry.name))
                       regular))))
      stats
      (fn [^fs-types.Context ctx ^types.Paths paths]
        "Summarize the given files in argument order."
        (let [report (file-summary.report ctx paths)]
          {:files (json.array report.files)
           :totals {:bytes report.bytes :lines report.lines :words report.words}}))
      report
      (fn [^types.Context ctx ^types.Paths argv]
        "List a directory and summarize its files."
        (stats ctx (files ctx argv)))
      write-json (fn [^io-types.OutputContext ctx ^unknown result]
                   (io.write-line ctx (json.encode result)))
      list-task (fn [^types.Context ctx ^types.Paths argv]
                  (let [result (files ctx argv)]
                    (write-json ctx result)
                    result))
      stats-task (fn [^types.ReportContext ctx ^types.Paths argv]
                   (let [result (stats ctx argv)]
                     (write-json ctx result)
                     result))
      report-task (fn [^types.Context ctx ^types.Paths argv]
                    (let [result (report ctx argv)]
                      (write-json ctx result)
                      result))]
  {:main report-task
   :tasks {:files list-task :stats stats-task :report report-task}})
