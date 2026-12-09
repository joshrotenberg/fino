(let [types (require "@fino/io-types")
      read-line (fn [^types.InputContext ctx]
                  "Read a line without its LF or CRLF ending, or return nil at EOF."
                  (ctx.io.read-line))
      write (fn [^types.WriteContext ctx ^string text]
              "Write bytes to standard output and flush."
              (ctx.io.write text))
      write-line (fn [^types.OutputContext ctx ^string text]
                   "Write bytes and a newline to standard output, then flush."
                   (ctx.io.write-line text))
      write-error (fn [^types.ErrorWriteContext ctx ^string text]
                    "Write bytes to standard error and flush."
                    (ctx.io.write-error text))
      write-error-line (fn [^types.ErrorContext ctx ^string text]
                         "Write bytes and a newline to standard error, then flush."
                         (ctx.io.write-error-line text))]
  {:read-line read-line :write write :write-line write-line :write-error write-error :write-error-line write-error-line})
