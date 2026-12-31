use std::{fs, path::Path, process::Command};

use fino::{
    Entry,
    mlua::{Function, Lua},
};

fn project(root: &Path, answer: &str) {
    fs::create_dir_all(root).unwrap();
    fs::write(
        root.join("fino.modules.toml"),
        "[packages]\nshared = { root = '../vendor' }\n[aliases]\nhelper = './helper.luau'\n\
         same = '../vendor/shared/client.lua'\n'shared.override' = './helper.luau'\n",
    )
    .unwrap();
    fs::write(
        root.join("helper.luau"),
        format!("return {{answer = {answer:?}}}"),
    )
    .unwrap();
    fs::write(
        root.join("main.luau"),
        r#"--!strict
        local dep = require("shared")
        local client = require("shared.client")
        local same = require("same")
        assert(client == same)
        local function answer(): string
            return dep.answer() .. require("shared.override").answer
        end
        return {answer = answer, main = function() print(answer()) end}
        "#,
    )
    .unwrap();
}

#[test]
fn dotted_dependencies_and_aliases_resolve_in_check_and_both_hosts() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("vendor/shared");
    fs::create_dir_all(&source).unwrap();
    fs::write(source.join("client.lua"), "return require('helper')").unwrap();
    fs::write(
        source.join("init.lua"),
        "local client = require('shared.client')\nreturn {answer = function() return client.answer end}",
    )
    .unwrap();

    let first = dir.path().join("first");
    let second = dir.path().join("second");
    project(&first, "one");
    project(&second, "two");
    let launcher = Path::new(env!("CARGO_BIN_EXE_fino"));
    let lua = Lua::new();

    for (project, expected) in [(&first, "oneone"), (&second, "twotwo"), (&first, "oneone")] {
        let entry = project.join("main.luau");
        let checked = Command::new(launcher)
            .current_dir(dir.path())
            .arg("check")
            .arg(&entry)
            .output()
            .unwrap();
        assert!(
            checked.status.success(),
            "{}",
            String::from_utf8_lossy(&checked.stderr)
        );
        fino::check_file(&entry).unwrap();

        let run = Command::new(launcher)
            .current_dir(dir.path())
            .arg(&entry)
            .output()
            .unwrap();
        assert!(
            run.status.success(),
            "{}",
            String::from_utf8_lossy(&run.stderr)
        );
        assert_eq!(String::from_utf8(run.stdout).unwrap().trim_end(), expected);

        let exports = fino::load_module(&lua, &entry).unwrap();
        let answer = exports.raw_get::<Function>("answer").unwrap();
        assert_eq!(answer.call::<String>(()).unwrap(), expected);
    }

    let bad = first.join("bad.luau");
    fs::write(
        &bad,
        "--!strict\nlocal dep = require('shared.client')\nlocal invalid: number = dep.answer\n",
    )
    .unwrap();
    let error = fino::check_file(&bad).unwrap_err();
    assert!(
        error.contains("bad.luau:3:") && error.contains("number"),
        "{error}"
    );
}

#[test]
fn the_former_module_names_are_unknown_to_both_loaders_and_checkers() {
    let dir = tempfile::tempdir().unwrap();
    let lua = Lua::new();
    let names = [
        "@fino/agent",
        "@fino/lua-wrapper-host",
        "@fino/lua-wrapper-host/luv",
        "@fino/lua-wrapper-host/dkjson",
        "@fino/lua-wrapper-host/posix-stdin",
    ];
    for (index, name) in names.into_iter().enumerate() {
        let entry = dir.path().join(format!("probe-{index}.luau"));
        fs::write(&entry, format!("--!strict\nreturn require({name:?})\n")).unwrap();
        let expected = format!("unknown standard module {name:?}");
        for args in [&["check"][..], &[]] {
            let output = Command::new(env!("CARGO_BIN_EXE_fino"))
                .args(args)
                .arg(&entry)
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(1));
            let error = String::from_utf8_lossy(&output.stderr);
            assert!(error.contains(&expected), "{error}");
        }
        let error = fino::check_file(&entry).unwrap_err();
        assert!(error.contains(&expected), "{error}");
        let error = fino::load_module(&lua, &entry).unwrap_err().to_string();
        assert!(error.contains(&expected), "{error}");
    }
}

fn run_wrapper_test(source: &str) -> mlua::Result<()> {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let library = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../lib/lua-wrapper-host");
    for file in ["host.luau", "luv.luau"] {
        fs::copy(library.join(file), root.join(file)).unwrap();
    }
    fs::write(
        root.join("fino.modules.toml"),
        "[aliases]\nwrapper_host = './host.luau'\nluv = './luv.luau'\n",
    )
    .unwrap();
    let entry = root.join("test.luau");
    fs::write(&entry, format!("-- fino: script\n{source}")).unwrap();

    let lua = Lua::new();
    let context = fino::standard_context(&lua, Default::default())?;
    let Entry::Script(program) = fino::load_entry(&lua, &entry)? else {
        panic!("expected a script entry");
    };
    program.call::<()>(context)
}

#[test]
fn the_wrapper_adapter_uses_the_current_scope_for_cached_modules() -> mlua::Result<()> {
    run_wrapper_test(
        r#"
        local task = require("@fino/task")
        local host = require("wrapper_host")
        local uv = require("luv")
        local ctx = ...
        local function settings(cwd)
            return {cwd = cwd, environment = {TEST = cwd}, spawn = function() error("unexpected spawn") end}
        end
        assert(task.current_scope() == nil)
        assert(not pcall(function() return uv.cwd() end))
        local saved
        host.scope(ctx, settings("outer"), function(outer)
            assert(task.current_scope() == outer and uv.cwd() == "outer")
            saved = uv.cwd
            assert(saved() == "outer")
            local env = uv.os_environ()
            env.TEST = "changed"
            assert(uv.os_environ().TEST == "outer")

            local timer = uv.new_timer()
            local pipe = uv.new_pipe()
            local fired = 0
            timer:start(0, 0, function() fired += 1 end)
            local ok, problem = pcall(host.scope, ctx, settings("inner"), function(inner)
                assert(task.current_scope() == inner and uv.cwd() == "inner")
                assert(not pcall(saved))
                assert(not pcall(timer.stop, timer))
                assert(not pcall(timer.close, timer))
                assert(not pcall(pipe.close, pipe))
                error("inner failure")
            end)
            assert(not ok and tostring(problem):find("inner failure", 1, true), tostring(problem))
            assert(task.current_scope() == outer and saved() == "outer")
            assert(not timer:is_closing() and not pipe:is_closing())
            outer.wait()
            assert(fired == 1, "the nested scope cancelled the owner's timer")
            timer:start(0, 0, function() fired += 1 end)
            assert(timer:stop())
            pipe:close()
            timer:close()
            outer.wait()
            assert(pipe:is_closing() and timer:is_closing() and fired == 1)
            outer.defer(function()
                assert(task.current_scope() == outer and uv.cwd() == "outer")
            end)
        end)
        assert(task.current_scope() == nil)
        assert(not pcall(function() return uv.cwd() end))
        assert(not pcall(saved))
        host.scope(ctx, settings("next"), function()
            assert(uv.cwd() == "next" and not pcall(saved))
        end)
        "#,
    )
}

#[test]
fn detached_wrapper_methods_use_the_original_handle_and_scope() -> mlua::Result<()> {
    run_wrapper_test(
        r#"
        local host = require("wrapper_host")
        local uv = require("luv")
        local ctx = ...
        local readCount = 0
        local settings = {
            cwd = ".",
            spawn = function()
                return {
                    pid = 42,
                    try_wait = function() return {status = 0} end,
                    try_read_stdout = function()
                        readCount += 1
                        return if readCount == 1 then "owner data" else ""
                    end,
                }
            end,
        }
        host.scope(ctx, settings, function(owner)
            local fired = 0
            local timer = uv.new_timer()
            timer:start(0, 0, function() fired += 1 end)

            local stdin, stdout, stderr = uv.new_pipe(), uv.new_pipe(), uv.new_pipe()
            uv.spawn("synthetic", {detached = true, env = {}, args = {}, stdio = {stdin, stdout, stderr}}, function() end)
            local start, readStart = timer.start, stdout.read_start
            local receiver = {
                arm = timer.arm,
                is_closing = function() return false end,
                stop = function() return true end,
            }
            host.scope(ctx, settings, function()
                local timerOk, timerError = pcall(start, receiver, 0, 0, function() fired += 100 end)
                local readOk, readError = pcall(readStart, receiver, function() end)
                local ownershipError = "Lua wrapper host resource belongs to another scope"
                assert(not timerOk and tostring(timerError):find(ownershipError, 1, true), tostring(timerError))
                assert(not readOk and tostring(readError):find(ownershipError, 1, true), tostring(readError))
            end)
            owner.wait()
            assert(fired == 1 and readCount == 0, "the nested scope changed an owner's handle")

            timer:start(0, 0, function() fired += 1 end)
            assert(start(receiver, 0, 0, function() fired += 10 end))
            assert(timer:stop())
            local received = {}
            readStart(receiver, function(problem, chunk)
                assert(problem == nil)
                table.insert(received, chunk or "EOF")
            end)
            owner.wait()
            assert(fired == 1, "stopping the rearmed timer left a callback pending")
            assert(table.concat(received, ",") == "owner data,EOF")
            stdout:close()
            assert(not pcall(readStart, receiver, function() end))
            timer:close()
            assert(not pcall(start, receiver, 0, 0, function() end))
        end)
        "#,
    )
}

#[test]
fn untyped_lua_packages_keep_lazy_requires_and_authored_modes() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path();
    let package = base.join("vendor/old");
    fs::create_dir_all(&package).unwrap();
    fs::write(
        base.join("fino.modules.toml"),
        "[packages]\nold = { root = 'vendor', untyped = true }\n",
    )
    .unwrap();
    fs::write(
        package.join("peer.lua"),
        "local root = require('old')\nreturn {value = 'ready', root = root}",
    )
    .unwrap();

    for (filename, first, second) in [
        ("root-first.luau", "old", "old.peer"),
        ("peer-first.luau", "old.peer", "old"),
    ] {
        let entry = base.join(filename);
        fs::write(
            &entry,
            format!(
                "--!strict\nrequire({first:?})\nrequire({second:?})\n                local a = require('old')\nreturn {{value = a.late()}}"
            ),
        )
        .unwrap();
        for mode in ["", "--!nocheck\n"] {
            fs::write(
                package.join("init.lua"),
                format!("{mode}return {{late = function() return require('old.peer').value end}}"),
            )
            .unwrap();
            fino::check_file(&entry).unwrap();
            let lua = Lua::new();
            let exports = fino::load_module(&lua, &entry).unwrap();
            assert_eq!(exports.raw_get::<String>("value").unwrap(), "ready");
        }
    }

    fs::write(
        package.join("checked.lua"),
        "--[[leading\ncomment]]\n--!strict\nlocal value: number = 'wrong'\nreturn {value = value}",
    )
    .unwrap();
    let entry = base.join("checked.luau");
    fs::write(&entry, "return require('old.checked')").unwrap();
    let error = fino::check_file(&entry).unwrap_err();
    assert!(
        error.contains("checked.lua:4:") && error.contains("number"),
        "{error}"
    );

    for code in [
        "return require('old.peer')",
        "return (function() return require('old.peer') end)()",
    ] {
        fs::write(package.join("init.lua"), code).unwrap();
        for filename in ["root-first.luau", "peer-first.luau"] {
            let error = fino::check_file(&base.join(filename)).unwrap_err();
            assert!(error.contains("cyclic import:"), "{error}");
        }
    }
}

#[test]
fn an_untyped_package_does_not_disable_checking_in_a_sibling_package() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path();
    fs::write(
        base.join("fino.modules.toml"),
        "[packages]\nold = { root = 'vendor', untyped = true }\ntyped = { root = 'vendor' }\n",
    )
    .unwrap();
    for package in ["old", "typed"] {
        let source = base.join("vendor").join(package);
        fs::create_dir_all(&source).unwrap();
        fs::write(source.join("init.lua"), "return math.sqrt('wrong')").unwrap();
    }

    let old = base.join("old.luau");
    fs::write(&old, "return require('old')").unwrap();
    fino::check_file(&old).unwrap();
    let typed = base.join("typed.luau");
    fs::write(&typed, "return require('typed')").unwrap();
    let error = fino::check_file(&typed).unwrap_err();
    let source = Path::new("typed").join("init.lua");
    assert!(
        error.contains(&format!("{}:1:", source.display())) && error.contains("number"),
        "{error}"
    );
}

#[test]
fn mixed_package_converted_and_strict_cycles_fail_in_both_import_orders() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path();
    let package = base.join("vendor/old");
    fs::create_dir_all(&package).unwrap();
    fs::write(
        base.join("fino.modules.toml"),
        "[packages]\nold = { root = 'vendor', untyped = true }\n",
    )
    .unwrap();
    fs::write(
        package.join("init.lua"),
        "return function() return require('../../converted.lua') end",
    )
    .unwrap();
    fs::write(
        base.join("strict.luau"),
        "--!strict\nreturn function() return require('old') end",
    )
    .unwrap();

    let mut markers = vec!["-- fino: aot"];
    if cfg!(feature = "lua-conversion") {
        markers.push("-- fino: lua54");
    }
    for marker in markers {
        fs::write(
            base.join("converted.lua"),
            format!("{marker}\nreturn function() return require('./strict.luau') end"),
        )
        .unwrap();
        let entry = base.join("entry.luau");
        let diagnostics =
            [("old", "./converted.lua"), ("./converted.lua", "old")].map(|(first, second)| {
                fs::write(
                    &entry,
                    format!("require({first:?}); return require({second:?})"),
                )
                .unwrap();
                let report = fino::check_file_report(&entry, Default::default());
                assert!(!report.ok);
                assert_eq!(report.diagnostics[0].code, "ImportCycle");
                report.diagnostics[0].clone()
            });
        assert_eq!(diagnostics[0], diagnostics[1]);
    }
}

#[test]
fn an_untyped_package_reports_a_required_missing_import_but_allows_optional_lookups() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path();
    let vendor = base.join("vendor");
    fs::create_dir(&vendor).unwrap();
    fs::write(
        base.join("fino.modules.toml"),
        "[packages]\nold = { root = 'vendor', untyped = true }\n",
    )
    .unwrap();
    let module = vendor.join("old.lua");
    let entry = base.join("entry.luau");
    fs::write(&entry, "return require('old')").unwrap();

    fs::write(&module, "return require('odl.peer')").unwrap();
    let report = fino::check_file_report(&entry, Default::default());
    assert!(!report.ok);
    let error = &report.diagnostics[0];
    assert_eq!(error.code, "ImportError");
    assert_eq!(error.range.as_ref().unwrap().start.line, 1);
    assert!(Path::new(error.path.as_ref().unwrap()).ends_with(Path::new("vendor").join("old.lua")));
    assert!(error.message.contains("odl.peer"));

    fs::write(
        &module,
        r#"
        if false then
            require("optional.branch")
            require("@lune/optional")
        end
        local short = false and require("optional.short")
        local available = pcall(require, "optional.protected")
        local function later()
            return require("optional.lazy")
        end
        return {optional = short or available, later = later}
        "#,
    )
    .unwrap();
    fino::check_file(&entry).unwrap();
    let lua = Lua::new();
    let exports = fino::load_module(&lua, &entry).unwrap();
    assert!(!exports.raw_get::<bool>("optional").unwrap());
    assert!(
        exports
            .raw_get::<Function>("later")
            .unwrap()
            .call::<()>(())
            .is_err()
    );
}
