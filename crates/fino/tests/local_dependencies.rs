use std::{fs, path::Path, process::Command};

use fino::{
    InlineLanguage,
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
fn the_wrapper_adapter_uses_the_current_scope_for_cached_modules() -> mlua::Result<()> {
    let lua = Lua::new();
    let context = fino::standard_context(&lua, Default::default())?;
    let program = fino::load_inline(
        &lua,
        InlineLanguage::Luau,
        r#"
        local task = require("@fino/task")
        local host = require("@fino/lua-wrapper-host")
        local uv = require("@fino/lua-wrapper-host/luv")
        local ctx = ...
        local function settings(cwd)
            return {cwd = cwd, environment = {TEST = cwd}, spawn = function() error("unexpected spawn") end}
        end
        assert(task.current_scope() == nil)
        assert(not pcall(function() return uv.cwd() end))
        host.scope(ctx, settings("outer"), function(outer)
            assert(task.current_scope() == outer and uv.cwd() == "outer")
            local env = uv.os_environ()
            env.TEST = "changed"
            assert(uv.os_environ().TEST == "outer")
            local ok = pcall(host.scope, ctx, settings("inner"), function(inner)
                assert(task.current_scope() == inner and uv.cwd() == "inner")
                error("inner failure")
            end)
            assert(not ok and task.current_scope() == outer and uv.cwd() == "outer")
            outer.defer(function()
                assert(task.current_scope() == outer and uv.cwd() == "outer")
            end)
        end)
        assert(task.current_scope() == nil)
        assert(not pcall(function() return uv.cwd() end))
        host.scope(ctx, settings("next"), function()
            assert(uv.cwd() == "next")
        end)
        "#,
    )?;
    program.call::<()>(context)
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
        package.join("init.lua"),
        "return {late = function() return require('old.peer').value end}",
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
        fino::check_file(&entry).unwrap();
        let lua = Lua::new();
        let exports = fino::load_module(&lua, &entry).unwrap();
        assert_eq!(exports.raw_get::<String>("value").unwrap(), "ready");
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

    fs::write(package.join("init.lua"), "return require('old.peer')").unwrap();
    for filename in ["root-first.luau", "peer-first.luau"] {
        let error = fino::check_file(&base.join(filename)).unwrap_err();
        assert!(error.contains("cyclic import:"), "{error}");
    }
}
