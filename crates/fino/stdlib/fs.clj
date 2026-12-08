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
          lines))
      list
      (fn [^types.ListingContext ctx ^string path]
        "List immediate directory entries in name order."
        (let [entries (ctx.fs.list path)
              ordered (table.clone entries)]
          (table.sort ordered (fn [^types.Entry a ^types.Entry b] (< a.name b.name)))
          ordered))]
  {:read-lines read-lines :list list})
