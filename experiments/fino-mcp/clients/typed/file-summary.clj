(let [mcp (require "@fino/mcp")
      json (require "@fino/json")
      summary (require "./file-summary-tool")]
  {:main (fn [^mcp.Context ctx ^mcp.Args argv]
           (assert (= (len argv) 3) "expected RUNNER DIRECTORY FILENAME")
           (let [options {:command (get argv 1) :args ["mcp" "serve" "--root" (get argv 2)]}]
             (mcp.with_stdio ctx options
               (fn [^mcp.Client client]
                 (json.encode (summary.call client {:file (get argv 3)}))))))})
