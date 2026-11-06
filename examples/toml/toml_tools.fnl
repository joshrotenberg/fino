;; Ordinary functions. Importing this module does not read files or load TOML.
(local input-limit (* 16 1024 1024))

(fn file-failure [path operation message code]
  (values nil {:kind :read : path : operation : message : code}))

(fn read [path ...]
  "Read one caller-relative TOML file into a live workspace; return workspace, nil or nil, failure. No output."
  (assert (and (= 0 (select :# ...)) (= :string (type path)) (> (# path) 0))
          "toml_tools.read expects exactly one nonempty filename")
  (local (file open-error open-code) (io.open path :rb))
  (if (not file) (file-failure path :open open-error open-code)
      (do
        ;; One byte above the codec limit detects oversized input without reading
        ;; the remainder. Close before requiring/decoding, including read errors.
        (local (read-ok text read-error read-code)
               (pcall file.read file (+ input-limit 1)))
        (local (close-ok closed close-error close-code) (pcall file.close file))
        (when (not read-ok) (error text 0))
        (when (not close-ok) (error closed 0))
        (if read-error
            (let [(_ failure) (file-failure path :read read-error read-code)]
              (when (not closed)
                (set failure.close-message close-error)
                (set failure.close-code close-code))
              (values nil failure))
            (not closed) (file-failure path :close close-error close-code)
            (let [toml (require :fino.toml)
                  (value failure) (toml.decode (or text ""))]
              (if failure
                  (do (set failure.path path) (values nil failure))
                  (let [workspace {: path : value}]
                    (fn encode []
                      "Encode the current workspace value; return text, nil or nil, failure without file writes or output."
                      (toml.encode workspace.value))
                    (set workspace.encode encode)
                    (values workspace nil))))))))

(fn run [path ...]
  "Inspect exactly one TOML FILE as a live workspace; raise expected read/decode failures for script/task callers. No output."
  (local (workspace failure) (read path ...))
  (when failure (error (.. failure.path ": " failure.message) 0))
  workspace)

{: read : run}
