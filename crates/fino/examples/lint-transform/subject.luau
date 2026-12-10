--!strict
-- fino: script
-- Keep the text "v1" in the comment.
local banner = "café🧪"; local unused = 0
local enabled = true
local version = if (enabled) then "v1" else "v10"
print(banner .. ":" .. version)
