(let [mcp (require "@fino/mcp")
      json (require "@fino/json")
      io (require "@fino/io")
      session-list (require "./session-list")
      view (require "./session-view")]
  {:main
   (fn [^view.Context ctx ^mcp.Args argv]
     (assert (= (len argv) 2) "expected DUE DIRECTORY")
     (let [options {:command (get argv 1) :args ["mcp" "--cwd" (get argv 2)]}
           result (mcp.with_stdio ctx options
                    (fn [^mcp.Client client]
                      (session-list.call client {:here true :n 3 :prompt_chars 1
                                                 :state ["at-rest" "idle" "waiting" "working"]})))
           report (view.summarize result)]
       (io.write-line ctx (json.encode report))
       report))})
