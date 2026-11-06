;; Explicit preparation; requiring this module performs no filesystem I/O.
(fn directories [...]
  "Prepare explicit directory paths in order with parents=true; retain results and stop at first failure. No printing."
  (local n (select :# ...))
  (assert (> n 0) "prepare needs DIR [DIR]...")
  (local paths [...])
  ;; Validate all paths before creating even the first directory.
  (for [index 1 n]
    (local path (. paths index))
    (assert (and (= :string (type path)) (> (# path) 0)
                 (not (string.find path "\0" 1 true)) (utf8.len path))
            "DIR must be a nonempty UTF-8 string without NUL"))
  (local fs (require :fino.fs))
  (local workspace {:success true :total n :completed 0 :steps []})
  (fn describe []
    "Describe this preparation's current results without creating directories."
    (if workspace.success
        (string.format "Prepared %d of %d directories." workspace.completed workspace.total)
        (string.format "Preparation stopped at %s (%s: %s); %d of %d completed."
                       workspace.failed.path workspace.failed.failure.kind
                       workspace.failed.failure.message workspace.completed workspace.total)))
  (set workspace.describe describe)
  (var index 1)
  (while (and workspace.success (<= index n))
    (local path (. paths index))
    (local (result failure) (fs.mkdir path {:parents true}))
    (local step {: path : result : failure})
    (table.insert workspace.steps step)
    (if result
        (set workspace.completed (+ workspace.completed 1))
        (do (set workspace.success false) (set workspace.failed step)))
    (set index (+ index 1)))
  workspace)

(fn run [...]
  "Prepare explicit DIR paths as a task; print a summary or raise, retaining earlier directories."
  (local workspace (directories ...))
  (assert workspace.success (workspace.describe))
  (print (workspace.describe))
  workspace)

{: directories : run}
