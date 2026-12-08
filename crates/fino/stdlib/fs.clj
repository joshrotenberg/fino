(let [types (require "@fino/fs-types")
      read-lines
      (fn [^types.Context ctx ^string path]
        "Read a file into lines. LF and CRLF terminate a line."
        (let [text (ctx.fs.read path)
              ^types.Lines lines (string.split text "\n")
              last (len lines)
              i 1]
          (while (< i last)
            (let [line (get lines i)]
              (when (= (string.sub line -1) "\r")
                (set! (get lines i) (string.sub line 1 -2))))
            (set! i (+ i 1)))
          (when (= (get lines last) "")
            (table.remove lines))
          lines))]
  {:read-lines read-lines})
