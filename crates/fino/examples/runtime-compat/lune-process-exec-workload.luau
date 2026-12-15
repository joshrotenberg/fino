--!strict
local process = require("@lune/process")

local function expect(result: process.ExecResult, ok: boolean, code: number, stdout: string, stderr: string)
    assert(result.ok == ok and result.code == code, "unexpected process status")
    assert(result.stdout == stdout and result.stderr == stderr, "unexpected captured bytes")
end

return function(python: string, child: string, cwd: string)
    local captured = process.exec(python, {child, "capture-keep", "two words", "--flag", ""}, {
        cwd = cwd,
        env = {FINO_COMPAT_OVERLAY = "overlay", FINO_COMPAT_EMPTY = ""},
    })
    expect(captured, false, 7,
        "two words|--flag||cwd fixture|overlay|inherited\n", "stderr fixture\n")
    local payload = "input" .. string.char(0, 255, 10)
    expect(process.exec(python, {child, "echo-both"}, {
        stdio = {stdin = payload, stdout = "default", stderr = "default"},
    }), true, 0, payload, string.reverse(payload))
    expect(process.exec(python, {child, "echo"}, {
        stdio = {stdin = buffer.fromstring(payload)},
    }), true, 0, payload, "")
    expect(process.exec(python, {child, "echo"}, {stdio = "default"}), true, 0, "", "")
    expect(process.exec(python, {child, "parent-env"}), true, 0, "", "")
    expect(process.exec(python, {child, "signal"}), true, 0, "", "")
    assert(not pcall(function()
        process.exec(cwd .. "/absent-executable")
    end), "missing executable succeeded")
    print("process.exec: captured status and bytes, argv, cwd, environment, stdin, signal, launch failure")
end
