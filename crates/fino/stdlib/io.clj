(let [types (require "@fino/io-types")
      write-line (fn [^types.OutputContext ctx ^string text]
                   "Write bytes and a newline to standard output, then flush."
                   (ctx.io.write-line text))
      write-error-line (fn [^types.ErrorContext ctx ^string text]
                         "Write bytes and a newline to standard error, then flush."
                         (ctx.io.write-error-line text))]
  {:write-line write-line :write-error-line write-error-line})
