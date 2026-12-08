(require-macros "../line-total/flow.clj" [->>])

(let [status (require "./status")
      array (require "@fino/array")
      io (require "@fino/io")
      main
      (fn [^status.Context ctx ^status.Args argv]
        (assert (<= (len argv) 1) "expected at most one Git working directory")
        (let [^status.Groups groups {}
              workspace {:root (or (get argv 1) ".") :groups groups}
              refresh
              (fn []
                "Read Git status and replace the report on this workspace."
                (let [stdout (status.read ctx workspace.root)]
                  (set! workspace.groups
                        (->> stdout status.parse (array.group-by status.directory)))
                  workspace))]
          (set! workspace.refresh refresh)
          (set! workspace.format (fn [] (status.format workspace.groups)))
          (refresh)
          (io.write-line ctx (workspace.format))
          workspace))]
  {:main main :tasks {:status main}})
