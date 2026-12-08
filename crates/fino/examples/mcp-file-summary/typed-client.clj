(let [mcp (require "@fino/mcp")
      io (require "@fino/io")
      json (require "@fino/json")
      summary (require "./file-summary-tool")
      types (require "./types")]
  {:main
   (fn [^types.Context ctx ^mcp.Args argv]
     (assert (= (len argv) 4) "expected RUNNER DIRECTORY TOOL FILENAME")
     (let [options {:command (get argv 1)
                    :args ["--mcp" "mcp" "serve" "--root" (get argv 2) (get argv 3)]}
           row (mcp.with_stdio ctx options
                 (fn [^mcp.Client client]
                   (summary.call client {:file (get argv 4)})))]
       (io.write-line ctx (json.encode row))
       row))})
