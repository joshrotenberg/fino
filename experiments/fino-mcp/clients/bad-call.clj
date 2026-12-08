(let [mcp (require "@fino/mcp")]
  {:summarize (fn [^mcp.Client client]
                (client.call_tool "file_summary_lisp" 42))})
