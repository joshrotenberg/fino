(require-macros "../line-total/flow.clj" [->>])

(let [status (require "./status")
      array (require "@fino/array")
      io (require "@fino/io")
      by-path (fn [^status.Row a ^status.Row b] (< a.path b.path))
      describe
      (fn [^status.Groups groups]
        (let [directories [] lines []]
          (each-kv [directory _ groups] (table.insert directories directory))
          (table.sort directories)
          (doseq [directory directories]
            (table.insert lines (str (status.escaped directory) "/"))
            (doseq [row (array.sort by-path (get groups directory))]
              (let [origin row.from]
                (table.insert lines (str "  " row.change " " (status.escaped row.path)
                                         (if origin (str " <- " (status.escaped origin)) ""))))))
          (if (= (len directories) 0) "clean" (table.concat lines "\n"))))
      main
      (fn [^status.Context ctx ^status.Args argv]
        (assert (<= (len argv) 1) "expected at most one Git working directory")
        (let [^status.Groups groups {}
              workspace {:root (or (get argv 1) ".") :groups groups}
              refresh
              (fn []
                "Read Git status and replace the report on this workspace."
                (let [result (ctx.process.run
                               ["git" "--no-optional-locks" "status" "--porcelain=v2" "-z" "--untracked-files=all" "--renames"]
                               {:cwd workspace.root})]
                  (when (not= result.status 0)
                    (error (str "git status exited " result.status ": " result.stderr)))
                  (set! workspace.groups
                        (->> result.stdout status.parse (array.group-by status.directory)))
                  workspace))]
          (set! workspace.refresh refresh)
          (set! workspace.format (fn [] (describe workspace.groups)))
          (refresh)
          (io.write-line ctx (workspace.format))
          workspace))]
  {:main main :tasks {:status main}})
