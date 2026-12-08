(let [host (require "@fino/host")
      process (require "@fino/process")
      env (require "@fino/env")
      io (require "@fino/io")]
  {:tasks
   {:stream (fn [^host.Context ctx _argv]
              (let [timeout (assert (tonumber (or (env.get ctx "FINO_DEMO_TIMEOUT_MS") "3000")))
                    result (process.run ctx ["/bin/sh" "child.sh" "lisp"]
                             {:stdout "inherit" :stderr "inherit" :timeout-ms timeout})]
                (assert result.success (string.format "child exited %d" result.status))))
    :after (fn [^host.Context ctx _argv]
             (io.write-line ctx "chain finished"))}})
