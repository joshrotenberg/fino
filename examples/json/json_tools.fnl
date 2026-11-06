;; Ordinary reusable functions; CLI discovery reads only fino.toml.
(local json (require :fino.json))

(fn run [text ...]
  "Decode one JSON document into an editable workspace with a reusable encoder. No output."
  (assert (= 0 (select :# ...)) "decode needs exactly one JSON document")
  (local (value failure) (json.decode text))
  (assert (not failure) (and failure failure.message))
  (local workspace {: value})
  (fn encode []
    "Encode the current workspace value; return text, nil or nil, failure without output."
    (json.encode workspace.value))
  (set workspace.encode encode)
  workspace)

{: run}
