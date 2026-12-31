--!strict
-- fino: script
-- Keep a list of tasks: add one, list the open ones and finish one by number.
-- The tasks are in todo.db, or in the file that TODO_DB names.
-- Exits with 1 when there is no open task with NUMBER, and 2 for wrong usage.
-- Usage: fino todo.luau add TEXT | list | done NUMBER
-- Replaces: `todo.sh add`, `todo.sh ls` and `todo.sh do` from todo.txt (shell)
local env = require("@fino/env")
local host = require("@fino/host")
local io = require("@fino/io")
local process = require("@fino/process")
local sqlite = require("@fino/sqlite")
local ctx, argv = host.arguments(...)

local usage = "usage: todo.luau add TEXT | list | done NUMBER"
local command = argv[1] or "list"
-- Joined, so the text needs no quotes in the shell. A line break would split a task in the list.
local rest = string.gsub(table.concat(argv, " ", 2), "%s+", " ")
local needsRest = command == "add" or command == "done"
if (not needsRest and command ~= "list") or needsRest ~= (string.find(rest, "%S") ~= nil)
    or (command == "done" and string.find(rest, "^%d+$") == nil) then
    process.exit(ctx, 2, usage)
end

sqlite.with_open(ctx, env.get(ctx, "TODO_DB") or "todo.db", function(db)
    db:execute("CREATE TABLE IF NOT EXISTS tasks (id INTEGER PRIMARY KEY, title TEXT NOT NULL, done INTEGER NOT NULL)")
    if command == "add" then
        db:execute("INSERT INTO tasks (title, done) VALUES (?, 0)", {rest})
        local id = db:query("SELECT last_insert_rowid()").rows[1][1]
        io.write_line(ctx, `added {id}: {rest}`)
    elseif command == "done" then
        if db:execute("UPDATE tasks SET done = 1 WHERE id = ? AND done = 0", {rest}) == 0 then
            process.exit(ctx, 1, `there is no open task {rest}`)
        end
        io.write_line(ctx, `finished {rest}`)
    else
        for _, row in sqlite.records(db:query("SELECT id, title FROM tasks WHERE done = 0 ORDER BY id")) do
            io.write_line(ctx, `{row.id}: {row.title}`)
        end
    end
end)
