--!strict
local sqlite = require("@fino/sqlite")
local io = require("@fino/io-types")

local function exercise(db: sqlite.Connection): string
    db:execute("CREATE TABLE entries (name TEXT UNIQUE, note TEXT, payload BLOB, sequence INTEGER)")
    local name = "a'); DROP TABLE entries; --"
    local payload = buffer.fromstring("\x00\xff\x80")
    local sequence = sqlite.integer("9223372036854775807")
    assert(db:execute("INSERT INTO entries VALUES (?1, ?2, ?3, ?4)", {name, sqlite.null, payload, sequence}) == 1)
    local result = db:query("SELECT name, note, payload, sequence FROM entries WHERE name = ?", {name})
    local row = assert(result.rows[1])
    local note, blob, wide = row[2], row[3], row[4]
    assert(#result.rows == 1 and result.columns[4] == "sequence" and row[1] == name)
    assert(sqlite.is_null(note) and sqlite.text(note) == nil and not sqlite.is_null(blob))
    local entry = sqlite.records(result)[1]
    assert(sqlite.text(entry.name) == name and entry.payload == blob)
    assert(typeof(blob) == "buffer" and buffer.tostring(blob) == buffer.tostring(payload))
    assert(type(wide) == "table" and wide.kind == "integer" and wide.decimal == sequence.decimal)

    local lost: sqlite.Statements? = nil
    local ok, failure = pcall(function()
        db:transaction(function(tx: sqlite.Statements)
            lost = tx
            tx:execute("INSERT INTO entries (name) VALUES (?)", {"roll back"})
            assert(not pcall(function() tx:execute("COMMIT") end), "raw COMMIT bypassed the transaction")
            error("fixture rollback")
        end)
    end)
    assert(not ok and string.find(tostring(failure), "fixture rollback", 1, true))
    local expired = assert(lost)
    assert(not pcall(function() expired:query("SELECT 1") end), "expired transaction still works")

    local committed = db:transaction(function(tx: sqlite.Statements): number
        return tx:execute("INSERT INTO entries (name) VALUES (?)", {"commit"})
    end)
    assert(committed == 1)
    local reverted = pcall(function()
        db:transaction(function(tx: sqlite.Statements)
            tx:execute("INSERT INTO entries (name) VALUES (?)", {"before conflict"})
            assert(not pcall(function()
                tx:execute("INSERT OR ROLLBACK INTO entries (name) VALUES (?)", {name})
            end))
            assert(not pcall(function()
                tx:execute("INSERT INTO entries (name) VALUES (?)", {"outside transaction"})
            end), "an automatically rolled-back transaction accepted a write")
        end)
    end)
    assert(not reverted, "transaction had already rolled back")
    assert(not pcall(function() db:query("SELECT ?") end), "missing binding accepted")
    assert(not pcall(function() db:execute("INSERT INTO entries (name) VALUES ('multi'); DELETE FROM entries") end))
    assert(not pcall(function() db:query("DELETE FROM entries RETURNING name") end), "query accepted a write")
    assert(not pcall(function() db:query("PRAGMA busy_timeout = 1") end), "query accepted a connection setting")
    assert(not pcall(function() db:query("SELECT CAST(x'ff' AS TEXT)") end), "query accepted invalid UTF-8 TEXT")
    assert(db:query("SELECT count(*) FROM entries").rows[1][1] == 2)
    return "bound NULL, BLOB and int64; committed 1; rolled back 2"
end

local function main(ctx: sqlite.Context & io.OutputContext, argv: {string})
    local saved: sqlite.Connection? = nil
    local report = sqlite.with_open(ctx, argv[1] or ":memory:", function(db: sqlite.Connection): string
        saved = db
        return exercise(db)
    end)
    local expired = assert(saved)
    assert(not pcall(function() expired:query("SELECT 1") end), "expired connection still works")
    ctx.io.write_line(report)
end

return {main = main, exercise = exercise}
