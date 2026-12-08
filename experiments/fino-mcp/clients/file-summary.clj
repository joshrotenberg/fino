(let [mcp (require "@fino/mcp")
      json (require "@fino/json")]
  {:main
   (fn [^mcp.Context ctx ^mcp.Args argv]
     (assert (= (len argv) 3) "expected RUNNER DIRECTORY FILENAME")
     (let [options {:command (get argv 1) :args ["mcp" "serve" "--root" (get argv 2)]}]
       (mcp.with_stdio ctx options
         (fn [^mcp.Client client]
           (let [tools (client.list_tools) results {} i 1]
             (while (<= i (len tools))
               (let [tool (get tools i)]
                 (set! (get results tool.name)
                       (client.call_tool tool.name {:file (get argv 3)})))
               (set! i (+ i 1)))
             (json.encode {:tools tools :results results}))))))})
