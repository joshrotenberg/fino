--!strict
-- Static signature. The runtime implementation is `host` in src/stdlib.rs, so
-- these imports are read by the type checker and never run.
local env = require("@fino/env-types")
local fs = require("@fino/fs-types")
local hash = require("@fino/hash")
local http = require("@fino/http")
local io = require("@fino/io-types")
local path = require("@fino/path-types")
local process = require("@fino/process")
local sqlite = require("@fino/sqlite")
local task = require("@fino/task-types")
local tcp = require("@fino/tcp")

export type Args = process.Args
export type Context = env.Context
    & fs.Context
    & fs.BoundedReadContext
    & fs.WriteContext
    & fs.WriteNewContext
    & fs.RemoveFileContext
    & fs.SymlinkContext
    & fs.ReadLinkContext
    & fs.HardLinkContext
    & fs.CopyFileContext
    & fs.CopyDirContext
    & fs.MoveFileContext
    & fs.MkdirContext
    & fs.RmdirContext
    & fs.MetadataContext
    & fs.ListingContext
    & fs.GlobContext
    & fs.WatchContext
    & fs.TempDirContext
    & fs.TempFileContext
    & hash.FileContext
    & http.Context
    & io.ByteInputContext
    & io.InputContext
    & io.OutputContext
    & io.WriteContext
    & io.ErrorContext
    & io.ErrorWriteContext
    & path.Context
    & path.NormalizeContext
    & path.BasenameContext
    & path.DirnameContext
    & process.Context
    & process.SpawnContext
    & process.PipelineContext
    & process.PtyContext
    & process.ExitContext
    & process.IdentityContext
    & sqlite.Context
    & task.Context
    & tcp.Context

local function arguments(ctx: Context, argv: Args): (Context, Args)
    return ctx, argv
end

return {arguments = arguments}
