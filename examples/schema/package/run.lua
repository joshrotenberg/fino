-- All paths belong to this package, independent of the caller's directory.
local here = assert(arg[0]):match("^(.*[/\\])") or "./"
package.path = here .. "lua/?.lua;" .. here .. "examples/?.lua"
package.cpath = ""
package.preload.fennel = function() error("No Fennel runtime in this package") end
assert(loadfile(here .. "examples/cli.lua"))()(require("quickstart"))
