--!strict
local workload = {}

export type Entry = {name: string, kind: string}
export type Result = {ok: boolean, code: number, stdout: string, stderr: string}

function workload.filesystem(
    root: string,
    join: (string, string) -> string,
    read: (string) -> string,
    list: (string) -> {Entry},
    matching: (string) -> {string},
    checkMetadata: (file: string, bytes: number, directory: string, missing: string) -> ()
)
    local text = read(join(root, "with space.txt"))
    assert(text == "first\r\nsecond\n", "file contents changed")
    local binary = join(root, "binary.bin")
    local data = read(binary)
    assert(data == string.char(0, 255, 10), "binary contents changed")
    local names = {}
    for _, entry in list(root) do
        table.insert(names, entry.name .. "=" .. entry.kind)
    end
    table.sort(names)
    assert(table.concat(names, ",") == "binary.bin=file,nested=directory,with space.txt=file")
    local paths = matching(root)
    table.sort(paths)
    assert(#paths == 2)
    assert(paths[1] == join(join(root, "nested"), "inner.txt"))
    assert(paths[2] == join(root, "with space.txt"))
    local missing = join(root, "missing")
    local ok = pcall(read, missing)
    assert(not ok, "a missing file should raise")
    checkMetadata(binary, #data, root, missing)
    print("filesystem: read, binary, list, recursive selection, missing file, metadata")

    local empty = join(join(root, "nested"), "empty")
    assert(#list(empty) == 0, "expected an empty directory")
    assert(not pcall(list, binary), "listing a regular file should raise")
    assert(not pcall(list, missing), "listing a missing directory should raise")
    assert(#list(empty) == 0, "expected an empty directory on retry")
    print("filesystem list: empty directory, file error, missing directory error, retry")
end

function workload.mutation(
    path: string,
    mkdir: (string) -> (),
    join: (string, string) -> string,
    write: (string, string) -> (),
    read: (string) -> string,
    size: (string) -> number?,
    removeFile: (string) -> (),
    removeDirectory: (string) -> ()
)
    mkdir(path)
    local file = join(path, "report.txt")
    write(file, "longer contents")
    write(file, "ok\n")
    assert(read(file) == "ok\n", "write should replace the previous contents")
    assert(size(file) == 3, "metadata should report byte length")
    removeFile(file)
    local ok = pcall(read, file)
    assert(not ok, "removed file is still readable")
    removeDirectory(path)
    print("filesystem mutation: mkdir, write, replace, metadata, remove")
end

function workload.captured(result: Result)
    assert(not result.ok and result.code == 7, "expected a normal exit with status 7")
    assert(result.stdout == "two words|--flag||cwd fixture|overlay|inherited\n",
        string.format("unexpected stdout %q", result.stdout))
    assert(result.stderr == "stderr fixture\n", string.format("unexpected stderr %q", result.stderr))
    print("process capture: argv, cwd, env overlay, stdout, stderr, exit status")
end

function workload.interactive(
    read: (number) -> string?,
    write: (string) -> (),
    close: () -> (),
    wait: () -> boolean
)
    local function expect(expected: string)
        local received = ""
        while #received < #expected do
            received ..= assert(read(#expected - #received), "child closed stdout early")
        end
        assert(received == expected, string.format("expected %q, got %q", expected, received))
    end
    expect("ready\n")
    write("script reply\n")
    close()
    expect("script reply\n")
    assert(read(1) == nil and wait(), "expected EOF and a successful exit")
    print("process handle: read, write, close, wait")
end

return workload
