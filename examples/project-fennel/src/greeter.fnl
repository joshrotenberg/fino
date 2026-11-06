;; This module also works from scripts, other functions and the REPL.
(fn hello [name ...]
  "Return an editable greeting workspace for exactly one NAME; no automatic output."
  (assert (and (= :string (type name)) (= 0 (select :# ...)))
          "hello expects exactly NAME")
  (local workspace {: name})
  (fn greet []
    "Greet the workspace's current name without printing."
    (.. "Hello, " workspace.name "!"))
  (set workspace.greet greet)
  (set workspace.hello hello)
  workspace)

{: hello}
