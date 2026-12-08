(let [mcp (require "@fino/mcp")
      summary (require "./file-summary-tool")]
  {:run (fn [^mcp.Client client]
          (summary.call client {:file 42}))})
