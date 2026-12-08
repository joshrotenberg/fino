(let [mcp (require "@fino/mcp")
      io (require "@fino/io")
      json (require "@fino/json")
      types (require "./types")
      main
      (fn [^types.Context ctx ^mcp.Args argv]
        (assert (= (len argv) 4) "expected RUNNER DIRECTORY TOOL FILENAME")
        (let [runner (get argv 1)
              directory (get argv 2)
              tool (get argv 3)
              filename (get argv 4)
              options {:command runner :args ["--mcp" "mcp" "serve" "--root" directory tool]}
              report (mcp.with_stdio ctx options
                       (fn [^mcp.Client client]
                         (let [tools (client.list_tools)
                               tool (get tools 1)]
                           (assert (and (= (len tools) 1) (= tool.name "file_summary"))
                                   "expected to discover file_summary")
                           {:tools tools :result (client.call_tool tool.name {:file filename})})))]
          (io.write-line ctx (json.encode report))
          report))]
  {:main main})
