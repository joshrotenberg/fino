local repl = require("repl")
repl.use(require("tools")) -- Sibling Fennel module, same runtime, any launch cwd.
print(greet(arg[1] or "world"))
