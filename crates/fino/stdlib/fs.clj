(let [types (require "@fino/fs-types")
      walking (require "@fino/fs-walk")
      watching (require "@fino/fs-watch")
      task (require "@fino/task-types")
      write
      (fn [^types.WriteContext ctx ^string path ^string contents]
        "Write bytes as a whole file using the host filesystem."
        (ctx.fs.write path contents))
      metadata
      (fn [^types.MetadataContext ctx ^string path]
        "Describe a path or return nil if it is missing."
        (ctx.fs.metadata path))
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
          ordered))
      walk
      (fn [^walking.Context ctx ^string directory ^walking.Depth max-depth]
        "Iterate descendants depth-first in name order, up to an optional depth."
        (walking.walk ctx list directory max-depth))
      temp-dir
      (fn [^types.TempDirContext ctx ^task.Scope scope ^types.TempParent parent]
        "Create a temporary directory owned by the task scope."
        (ctx.fs.temp_dir (scope.resource_owner) parent))
      temp-file
      (fn [^types.TempFileContext ctx ^task.Scope scope ^types.TempParent parent]
        "Create an empty temporary file owned by the task scope."
        (ctx.fs.temp_file (scope.resource_owner) parent))
      glob
      (fn [^types.GlobContext ctx ^string directory ^string pattern]
        "Find regular files matching a directory-relative glob in path order."
        (let [ordered (table.clone (ctx.fs.glob directory pattern))]
          (table.sort ordered)
          ordered))]
  {:read-lines read-lines :write write :metadata metadata :list list :walk walk
   :temp_dir temp-dir :temp_file temp-file :glob glob :watch watching.watch})
