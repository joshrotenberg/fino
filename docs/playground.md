# Playground

Edit the script and run it here. It runs in your browser, and nothing is sent to a server. The first run loads Fino, about 2 MB.

<div id="fino-playground">

This copy of the documentation has no playground, or JavaScript is off. [Install Fino](guide/install.md) to run this script.

```luau
--!strict
local csv = require("@fino/csv")
local fs = require("@fino/fs")
local host = require("@fino/host")
local json = require("@fino/json")
local ctx = host.arguments(...)

fs.write(ctx, "prices.csv", "item,price\ntea,4.50\nmug,12\n")

local rows = csv.decode(fs.read(ctx, "prices.csv"))
local total = 0
for index, row in rows do
    if index > 1 then
        total += tonumber(row[2]) or 0
    end
end
print(json.encode({items = #rows - 1, total = total}))
```

<!-- sample: output -->

```text
{"items":2,"total":16.5}
```

</div>

**Run** does what `fino main.luau` does, and **Check** what `fino check main.luau` does. The samples in this documentation that work here have a **Run** button too.

## What works

- The language, the type checker and the modules that work on values, such as `json`, `csv`, `toml`, `yaml`, `regex`, `time` and `array`.
- Files. They are in memory, start empty and are gone after the run. A script can write 64 MiB.
- Tasks, waits and time limits.

A script ends after 5 seconds. Luau values can take 256 MiB of memory.

## What does not work

A browser page cannot start programs, listen on a port or open a database file. `process`, `http`, `tcp`, `sqlite` and `fs.watch` can be required and checked, and a call to them fails with an error such as `process.run is not available in the playground. Install Fino to run this script.` `@fino/mcp` is not part of the playground, so **Run** and **Check** both report an error where a script requires it.

There is no standard input, and there are no arguments. `process.exit` works. The number at the end of a file error differs from the one on your system: a missing file is `os error 44` here.
