(let [host (require "@fino/host")
      fs (require "@fino/fs")
      io (require "@fino/io")]
  {:tasks
   {:count-lines (fn [^host.Context ctx _argv]
                   (io.write-line ctx
                     (string.format "Lisp counted %d lines"
                       (len (fs.read-lines ctx "fino.toml")))))
    :finish (fn [^host.Context ctx ^host.Args argv]
              (io.write-line ctx (table.concat argv "|")))}})
