#![cfg(unix)]

use fino::{Interrupted, Runtime, ScriptLanguage};
use mlua::{Table, Value};
use std::time::{Duration, Instant};

fn runtime() -> Runtime {
    let runtime = Runtime::new().unwrap();
    runtime
        .lua()
        .globals()
        .set("EXE", env!("CARGO_BIN_EXE_fino"))
        .unwrap();
    runtime
}

#[test]
fn literal_argv_child_context_path_and_environment_are_isolated() {
    let temp = tempfile::Builder::new()
        .prefix("fino process café ")
        .tempdir()
        .unwrap();
    let runtime = runtime();
    let lua = runtime.lua();
    lua.globals()
        .set("ROOT", temp.path().to_str().unwrap())
        .unwrap();
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_fino"), temp.path().join("child")).unwrap();
    let cwd = std::env::current_dir().unwrap();
    let path = std::env::var_os("PATH");
    lua.load(r#"
        local p = require('fino.process')
        local arguments = {'two words', '', '$(touch NEVER)', '*.fnl', ';', "'quoted'", 'café'}
        local args = {'./child', '--language', 'lua', '-e',
          "assert(os.getenv('FINO_CHILD') == 'yes'); assert(os.getenv('PATH') == nil); for i=1,#arg do io.write(#arg[i], ':', arg[i]) end"}
        for _, v in ipairs(arguments) do args[#args+1] = v end
        local r, e = p.run(args, {cwd=ROOT, env={FINO_CHILD='yes', PATH=false}})
        assert(r and not e and r.success and r.code == 0 and r.signal == nil, e and e.message)
        local expected = ''
        for _, v in ipairs(arguments) do expected = expected .. #v .. ':' .. v end
        assert(r.stdout == expected and r.stderr == '')
        assert(r['stdin-bytes'] == 0 and r['stdin-complete'])
        local q = assert(p.run({'child', '--language', 'lua', '-e', 'io.write("path")'},
                               {cwd=ROOT, env={PATH=ROOT}}))
        assert(q.success and q.stdout == 'path', q.stderr)
        local eof = assert(p.run({EXE, '--language', 'lua', '-e', 'assert(io.read("a") == "")'}))
        assert(eof.success, eof.stderr)
    "#).exec().unwrap();
    assert!(!temp.path().join("NEVER").exists());
    assert_eq!(std::env::current_dir().unwrap(), cwd);
    assert_eq!(std::env::var_os("PATH"), path);
    assert!(std::env::var_os("FINO_CHILD").is_none());
}

#[test]
fn concurrent_binary_io_early_stdin_closure_and_exact_budget() {
    runtime().lua().load(r#"
        local p = require('fino.process')
        local all = {}; for n=0,255 do all[#all+1]=string.char(n) end
        local bytes = string.rep(table.concat(all), 1024)
        local source = [[local b={}; for n=0,255 do b[#b+1]=string.char(n) end
          b=string.rep(table.concat(b),1024); io.write(b); io.stderr:write(b)
          assert(io.read('a') == b)]]
        local r = assert(p.run({EXE, '--language', 'lua', '-e', source}, {input=bytes}))
        assert(r.success and r.stdout == bytes and r.stderr == bytes, r.stderr)
        assert(r['stdin-complete'] and r['stdin-bytes'] == #bytes)
        local r = assert(p.run({EXE, '--language', 'lua', '-e', 'io.stdin:close()'},
                              {input=string.rep('x',16*1024*1024)}))
        assert(r.success and not r['stdin-complete'] and r['stdin-bytes'] < 16*1024*1024)
        local r = assert(p.run({EXE,'--language','lua','-e','io.write("1234")'}, {['max-output']=4}))
        assert(r.success and r.stdout == '1234')
    "#).exec().unwrap();
}

#[test]
fn statuses_spawn_errors_and_bounded_partial_capture_are_distinct() {
    runtime().lua().load(r#"
        local p = require('fino.process')
        local r, e = p.run({EXE,'--language','lua','-e','io.write("out"); io.stderr:write("err"); os.exit(7)'})
        assert(r and not e and not r.success and r.code == 7 and r.signal == nil)
        assert(r.stdout == 'out' and r.stderr == 'err')
        local r, e = p.run({'/definitely/no/fino-process-executable'})
        assert(r == nil and e.kind == 'spawn' and e['os-code'] and e.partial == nil)
        local r = assert(p.run({'/bin/sh','-c','kill -TERM $$'}))
        assert(not r.success and r.code == nil and r.signal == 15)
        for _, limit in ipairs({1, 1048576, 16*1024*1024}) do
          local r, e = p.run({EXE,'--language','lua','-e',
            'while true do io.write(string.rep("x",8192)); io.stderr:write("y") end'},
            {['max-output']=limit})
          assert(r == nil and e.kind == 'output-limit')
          assert(#e.partial.stdout + #e.partial.stderr == limit)
          assert(e.partial.signal == 9 and not e.partial.success)
        end
    "#).exec().unwrap();
}

#[test]
fn validation_uses_raw_entries_and_finishes_before_spawn() {
    let temp = tempfile::tempdir().unwrap();
    let runtime = runtime();
    runtime
        .lua()
        .globals()
        .set("MARKER", temp.path().join("effect").to_str().unwrap())
        .unwrap();
    runtime
        .lua()
        .load(
            r#"
        local p = require('fino.process')
        local source = 'assert(io.open(' .. string.format('%q', MARKER) .. ',"w")):close()'
        local argv = {EXE, '--language', 'lua', '-e', source}
        local options = {
          {unknown=true}, {cwd=''}, {cwd=1}, {cwd='a\0b'}, {env={A=true}},
          {env={['A=B']='x'}}, {env={['']='x'}}, {env={A='x\0'}},
          {input=false}, {input=string.rep('x',16*1024*1024+1)},
          {['max-output']=0}, {['max-output']=1.5}, {['max-output']=16*1024*1024+1},
          {stdout=true}, {stderr=1}, {stdout='tee'}, {stderr='INHERIT'},
          {stdout='inherit\0'}, {stderr='\255'},
          {stdout='inherit',stderr='inherit',['max-output']=0}}
        for _, opts in ipairs(options) do assert(not pcall(p.run, argv, opts)) end
        for _, args in ipairs({{}, {[2]=EXE}, {EXE, true}, {EXE, extra='x'}, {'a\0'}, {'\255'}}) do
          assert(not pcall(p.run,args))
        end
        assert(not pcall(p.run, argv, nil, 'extra'))
        local mt = {__pairs=function() error('META_PAIRS') end,
                    __index=function() error('META_INDEX') end,
                    __len=function() error('META_LEN') end}
        local r = assert(p.run(setmetatable({EXE, '--language', 'lua', '-e', 'return 0'}, mt),
                               setmetatable({env=setmetatable({},mt)}, mt)))
        assert(r.success)
    "#,
        )
        .exec()
        .unwrap();
    assert!(!temp.path().join("effect").exists());
}

#[test]
fn embedding_output_modes_preserve_arity_status_and_partial_capture() {
    let runtime = runtime();
    runtime
        .run_source(
            br#"
        local p = require('fino.process')
        local r, e = p.run({EXE,'--language','lua','-e','io.stderr:write("captured")'},
                           {stdout='inherit',stderr='capture'})
        assert(r and e == nil and r.success and r.stdout == nil and r.stderr == 'captured')
        assert(select('#', p.run({EXE,'--language','lua','-e','assert(io.read("a") == "")'},
                                 {stdout='inherit',stderr='inherit'})) == 2)
        local r = assert(p.run({EXE,'--language','lua','-e','io.write("out"); os.exit(7)'},
                               {stdout='capture',stderr='inherit'}))
        assert(not r.success and r.code == 7 and r.stdout == 'out' and r.stderr == nil)
        local r = assert(p.run({EXE,'--language','lua','-e','return 42'},
                               {stdout='inherit',stderr='inherit'}))
        assert(r.success and r.stdout == nil and r.stderr == nil and r['stdin-complete'])
        local r, e = p.run({EXE,'--language','lua','-e','io.stderr:write("abcd")'},
                           {stdout='inherit',['max-output']=3})
        assert(r == nil and e.kind == 'output-limit' and e.partial.stdout == nil)
        assert(e.partial.stderr == 'abc')
        local r, e = p.run({'/definitely/no/fino-process-executable'},
                           {stdout='inherit',stderr='inherit'})
        assert(r == nil and e.kind == 'spawn' and e.partial == nil)
        return r, e
    "#,
            "embedded-inherited-output",
            ScriptLanguage::Lua,
            &[],
        )
        .unwrap();
}

#[test]
fn descendant_held_pipes_are_a_partial_failure_after_root_exit() {
    let runtime = runtime();
    let start = Instant::now();
    let (result, failure): (Value, Table) = runtime
        .lua()
        .load(
            r#"
        return require('fino.process').run({'/bin/sh','-c','printf ROOT; sleep 1 & exit 0'})
    "#,
        )
        .eval()
        .unwrap();
    assert!(result.is_nil());
    assert_eq!(
        failure.get::<String>("kind").unwrap(),
        "pipe-open-after-exit"
    );
    let partial: Table = failure.get("partial").unwrap();
    assert_eq!(partial.get::<String>("stdout").unwrap(), "ROOT");
    assert!(partial.get::<bool>("success").unwrap());
    assert!(
        start.elapsed() < Duration::from_millis(900),
        "{:?}",
        start.elapsed()
    );
    // This deliberately surviving descendant is self-terminating, as documented.
    std::thread::sleep(Duration::from_secs(1));
}

#[test]
fn embedding_interrupt_during_blocked_pipe_preserves_identity_and_next_run() {
    for (noisy, inherited) in [(false, false), (true, false), (false, true)] {
        let temp = tempfile::tempdir().unwrap();
        let marker = temp.path().join("ready");
        let runtime = runtime();
        runtime
            .lua()
            .globals()
            .set("MARKER", marker.to_str().unwrap())
            .unwrap();
        runtime.lua().globals().set("NOISY", noisy).unwrap();
        runtime.lua().globals().set("INHERITED", inherited).unwrap();
        let interrupt = runtime.interrupt_handle();
        let worker = std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !marker.exists() {
                assert!(Instant::now() < deadline, "child did not start");
                std::thread::sleep(Duration::from_millis(2));
            }
            assert!(interrupt.request());
        });
        let error = runtime.run_source(br#"
        local body = NOISY and 'io.write(string.rep("x",8192)); io.stdout:flush(); for n=1,10000 do math.sqrt(n) end' or ''
        local source = 'assert(io.open(' .. string.format('%q',MARKER) .. ',"w")):close(); while true do ' .. body .. ' end'
        return require('fino.process').run({EXE,'--language','lua','-e',source},
                                          {input=string.rep('x',1024*1024), ['max-output']=16*1024*1024,
                                           stdout=INHERITED and 'inherit' or 'capture',
                                           stderr=INHERITED and 'inherit' or 'capture'})
    "#, "process-interrupt", ScriptLanguage::Lua, &[]).unwrap_err();
        worker.join().unwrap();
        assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
        assert!(!runtime.interrupt_handle().is_requested());
        let values = runtime
            .run_source(b"return 42", "next", ScriptLanguage::Lua, &[])
            .unwrap();
        assert_eq!(values[0].as_integer(), Some(42));
    }
}

#[test]
fn inherited_descriptors_do_not_delay_root_return_for_descendant_eof() {
    let runtime = runtime();
    let start = Instant::now();
    runtime
        .lua()
        .load(
            r#"
        local r = assert(require('fino.process').run({'/bin/sh','-c','sleep 1 & exit 0'},
                                                    {stdout='inherit',stderr='inherit'}))
        assert(r.success and r.stdout == nil and r.stderr == nil)
    "#,
        )
        .exec()
        .unwrap();
    assert!(start.elapsed() < Duration::from_millis(900));
    // Deliberately inherited descriptors may outlive the owned/reaped root.
    // This local fixture descendant terminates itself; no later group signalling.
    std::thread::sleep(Duration::from_secs(1));
}
