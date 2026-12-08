(let [summary (require "./summary")]
  {:tool {:name "file_summary_lisp"
          :description summary.description
          :input summary.input
          :output summary.output}
   :run (fn [^summary.Args args ^summary.Context ctx]
          (summary.count (ctx.fs.read args.file) args.file))})
