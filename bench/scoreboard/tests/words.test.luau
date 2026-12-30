--!strict
-- Words and numbers, and the options of the commands.
local command = require("../lib/command")
local support = require("./support")
local test = require("@fino/test")
local text = require("../lib/text")

local OPTIONS: {command.Option} = {
    {name = "fino", kind = "label", many = true},
    {name = "quick", kind = "flag", help = "short"},
    {name = "only", kind = "list"},
    {name = "keep-work", kind = "flag"},
    {name = "reps", kind = "integer"},
    {name = "sizes", kind = "integers"},
    {name = "timeout", kind = "number"},
}

local function refused(options: {command.Option}, argv: {string}, operands: number, message: string)
    local ok, failure = pcall(command.parse, options, argv, operands)
    assert(not ok, "the arguments were accepted")
    support.contains(tostring(failure), message)
end

return {
    ["plurals"] = function()
        test.equal(text.plural(1, "launch"), "1 launch")
        test.equal(text.plural(7, "launch"), "7 launches")
        test.equal(text.plural(5, "pass"), "5 passes")
        test.equal(text.plural(3, "run"), "3 runs")
        test.equal(text.plural(1000, "run"), "1,000 runs")
    end,

    ["numbers with separators"] = function()
        test.equal(text.grouped(0), "0")
        test.equal(text.grouped(999), "999")
        test.equal(text.grouped(1234567), "1,234,567")
        test.equal(text.grouped(-1234.5, 2), "-1,234.50")
    end,

    ["an excerpt keeps the start and the end and never splits a character"] = function()
        test.equal(text.excerpt("  one\n two\t three ", 40), "one two three")
        local cut = text.excerpt(("é"):rep(50) .. ("x"):rep(50), 30)
        test.equal(cut, ("é"):rep(20) .. " … " .. ("x"):rep(10))
    end,

    ["output that is not UTF-8 becomes UTF-8"] = function()
        test.equal(text.valid_utf8("a\xFFb"), "a\u{FFFD}b")
        test.equal(text.valid_utf8("é"), "é")
        test.equal(text.strip_ansi("\27[31mred\27[0m"), "red")
    end,

    ["a command line survives quoting"] = function()
        test.equal(text.shell_join({"a/b", "x y", "", "it's"}), [[a/b 'x y' '' 'it'"'"'s']])
        test.equal(text.escape_html([[<a href="x">'&]]), "&lt;a href=&quot;x&quot;&gt;&#x27;&amp;")
    end,

    ["options"] = function()
        local parsed = command.parse(OPTIONS, {
            "--fino", "a=/x", "--fino=b=/y=z", "--quick", "--only", "tasks,vm", "--keep-work", "--sizes=8,64", "file",
            "--timeout", "1.5", "--reps", "3",
        }, 1)
        support.same(parsed.values, {
            fino = {{label = "a", path = "/x"}, {label = "b", path = "/y=z"}}, quick = true, only = {"tasks", "vm"},
            keep_work = true, sizes = {8, 64}, timeout = 1.5, reps = 3,
        })
        support.same(parsed.operands, {"file"})
    end,

    ["arguments that are not usable"] = function()
        refused(OPTIONS, {"--nonsense"}, 0, "unknown option --nonsense")
        refused(OPTIONS, {"-x"}, 0, "unknown option -x")
        refused(OPTIONS, {"--reps"}, 0, "--reps needs a value")
        refused(OPTIONS, {"--only", "--quick"}, 0, "--only needs a value")
        refused(OPTIONS, {"--reps", "1.5"}, 0, "--reps wants a whole number")
        refused(OPTIONS, {"--timeout", "nan"}, 0, "--timeout wants a number")
        refused(OPTIONS, {"--quick=1"}, 0, "--quick takes no value")
        refused(OPTIONS, {"--fino", "/x"}, 0, "wants LABEL=PATH")
        refused(OPTIONS, {"--fino", "a b=/x"}, 0, "wants LABEL=PATH")
        refused(OPTIONS, {"--fino", "a=/x", "--fino", "a=/y"}, 0, "labels must be distinct")
        refused(OPTIONS, {"extra"}, 0, "unexpected argument extra")
        refused(OPTIONS, {}, 1, "an argument is missing")
        refused({{name = "label", kind = "text", required = true}}, {}, 0, "--label is required")
    end,
}
