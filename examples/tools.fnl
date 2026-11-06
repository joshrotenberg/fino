;; A module usable from the REPL, Fennel scripts, or Lua scripts.
{:name :example.tools
 :exports {:greet (fn [name] (.. "Hello, " name "!"))}
 :docs {:greet {:args [:name] :doc "Greet someone by name."}}
 :inspectors [{:name "Task"
               :test (fn [x] (and (= :table (type x)) (= :task x.kind)))
               :inspect (fn [x] (.. "status: " x.status))}]}
