use fino::{Interrupted, Runtime, ScriptLanguage};
use mlua::{Function, Table};

#[test]
fn modules_are_lazy_and_do_not_consult_host_argument_metamethods() {
    let runtime = Runtime::new().unwrap();
    runtime
        .lua()
        .load(
            r#"
        assert(package.loaded['fino.cli'] == nil and package.loaded['fino._argparse'] == nil)
        assert(type(package.preload['fino.cli']) == 'function')
        assert(type(package.preload['fino._argparse']) == 'function')
        arg = setmetatable({}, {__index=function() error('ARG_GETTER') end})
    "#,
        )
        .exec()
        .unwrap();
    runtime
        .check_source(b"(require :fino.cli)", "check-only", ScriptLanguage::Fennel)
        .unwrap();
    runtime
        .compile_source(b"(require :fino.cli)", "compile-only")
        .unwrap();
    runtime
        .lua()
        .load(
            r#"
        assert(package.loaded['fino.cli'] == nil and package.loaded['fino._argparse'] == nil)
        local cli = require('fino.cli')
        assert(rawequal(cli, require('fino.cli')))
        assert(package.loaded['fino._argparse'].version == '0.7.2')
        local spec = {name='example'}
        assert(cli.parse(spec, {}).options)
        assert(cli.help(spec):find('Usage: example',1,true))
    "#,
        )
        .exec()
        .unwrap();
    assert!(
        Runtime::new()
            .unwrap()
            .lua()
            .load("return package.loaded['fino.cli'] == nil")
            .eval::<bool>()
            .unwrap()
    );
}

#[test]
fn parsing_preserves_token_bytes_metadata_arity_and_independent_results() {
    Runtime::new().unwrap().lua().load(r#"
        local cli = require('fino.cli')
        local spec = {name='test',operand='FILE',options={
          {name='help',short='h',kind='flag'},
          {name='verbose',short='v',kind='flag'},
          {name='format',short='f',kind='string',metavar='FORMAT'},
          {name='arguments',kind='string'},
        }}
        local argv = {[0]='script',[-1]='interpreter',n=6,
                      'first\0\255','-vh','--format=json','--arguments=ok','same','same'}
        local r,e = cli.parse(spec,argv)
        assert(r and e == nil and r.options.help and r.options.verbose)
        assert(r.options.format == 'json' and r.options.arguments == 'ok')
        assert(#r.arguments == 3 and r.arguments[1] == 'first\0\255')
        assert(r.arguments[2] == r.arguments[3] and argv[2] == '-vh' and argv.n == 6)
        assert(select('#',cli.parse(spec,argv)) == 2)
        r.arguments[1]='edited'; r.options.help=false
        assert(argv[1] == 'first\0\255')
        local fresh = assert(cli.parse(spec,{}))
        assert(fresh.options.help == false and fresh.options.verbose == false)
        assert(fresh.options.format == nil and #fresh.arguments == 0)
        local r = assert(cli.parse(spec,{'--','--help','-17',''}))
        assert(r.options.help == false and #r.arguments == 3 and r.arguments[3] == '')
        local r = assert(cli.parse(spec,{'--format',''})); assert(r.options.format == '')
        local r = assert(cli.parse(spec,{'--format=-negative'})); assert(r.options.format == '-negative')
        local r = assert(cli.parse(spec,{'-fattached'})); assert(r.options.format == 'attached')
        local r = assert(cli.parse(spec,{'-'})); assert(r.arguments[1] == '-')
        for _,argv in ipairs({{'--unknown'},{'--form','x'},{'--help=false'},
                              {'--format'},{'--format','--help'},{'-h','--help'},
                              {'--help','--unknown'},{'-17'}}) do
          local r,e=cli.parse(spec,argv)
          assert(r == nil and e.kind == 'argument' and type(e.message) == 'string')
          assert(select('#',cli.parse(spec,argv)) == 2)
        end
    "#).exec().unwrap();
}

#[test]
fn raw_validation_rejects_bad_shapes_before_engine_construction() {
    Runtime::new().unwrap().lua().load(r#"
        local cli=require('fino.cli')
        local Parser=getmetatable(require('fino._argparse')('test'))
        local meta=getmetatable(Parser)
        local original=meta.__call
        local calls=0
        meta.__call=function(...) calls=calls+1; return original(...) end
        local spec={name='test'}
        local mt={__index=function() error('INDEX') end,__pairs=function() error('PAIRS') end,
                  __len=function() error('LEN') end,__tostring=function() error('STRING') end}
        for _,argv in ipairs({false,3,'x',{[2]='hole'},{'a',false},{'a',n=2},
                               {n=false},{[1.5]='fraction'},{extra='x'}}) do
          local ok,e=pcall(cli.parse,spec,argv)
          assert(not ok and e:find('fino.cli:',1,true))
        end
        for _,spec in ipairs({false,{}, {name=false},{name=''}, {name='x',unknown=true},
          {name='x',description=false},{name='x',operand=''}, {name='x',options=false},
          {name='x',options={[2]={name='x',kind='flag'}}},
          {name='x',options={{name='UPPER',kind='flag'}}},
          {name='x',options={{name='x',kind='number'}}},
          {name='x',options={{name='x',kind='flag',metavar='X'}}},
          {name='x',options={{name='x',short='17',kind='flag'}}},
          {name='x',options={{name='x',kind='flag',action=function() error('ACTION') end}}},
          {name='x',options={{name='x',kind='flag'},{name='x',kind='string'}}},
          {name='x',options={{name='x',short='a',kind='flag'},{name='y',short='a',kind='flag'}}}}) do
          assert(not pcall(cli.parse,spec,{}))
          assert(not pcall(cli.help,spec))
        end
        assert(not pcall(cli.parse,spec,{},'extra'))
        assert(not pcall(cli.help,spec,'extra'))
        assert(calls == 0)
        local spec=setmetatable({name='raw',options=setmetatable({
          setmetatable({name='help',kind='flag'},mt)},mt)},mt)
        local r,e=cli.parse(spec,setmetatable({'--help',n=1},mt))
        assert(r.options.help and e == nil and calls == 1)
        assert(cli.help(spec):find('--help',1,true))
        meta.__call=original
    "#).exec().unwrap();
}

#[test]
fn unexpected_engine_errors_keep_identity_and_do_not_become_argument_failures() {
    Runtime::new()
        .unwrap()
        .lua()
        .load(
            r#"
        local cli=require('fino.cli')
        local Parser=getmetatable(require('fino._argparse')('test'))
        local original=Parser._parse
        local tagged={kind='user-error'}
        Parser._parse=function() error(tagged,0) end
        local ok,e=pcall(cli.parse,{name='test'},{})
        assert(not ok and rawequal(e,tagged))
        Parser._parse=original
        assert(cli.parse({name='test'},{}))
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
fn actual_interruption_inside_engine_is_typed_and_next_evaluation_works() {
    let runtime = Runtime::new().unwrap();
    let interrupt = runtime.interrupt_handle();
    runtime
        .lua()
        .globals()
        .set(
            "request_inside_engine",
            runtime
                .lua()
                .create_function(move |_, ()| {
                    assert!(interrupt.request());
                    Ok(())
                })
                .unwrap(),
        )
        .unwrap();
    runtime
        .lua()
        .load(
            r#"
        local cli=require('fino.cli')
        local Parser=getmetatable(require('fino._argparse')('test'))
        local original=Parser._parse
        Parser._parse=function(self,argv,handler)
          Parser._parse=original
          request_inside_engine()
          local sum=0; for n=1,100000 do sum=sum+n end
          return original(self,argv,handler)
        end
    "#,
        )
        .exec()
        .unwrap();
    let error = runtime
        .run_source(
            b"return require('fino.cli').parse({name='test'}, {})",
            "cli-interrupt",
            ScriptLanguage::Lua,
            &[],
        )
        .unwrap_err();
    assert!(error.downcast_ref::<Interrupted>().is_some(), "{error}");
    let results = runtime
        .run_source(
            b"return require('fino.cli').parse({name='next'}, {'retained'})",
            "next",
            ScriptLanguage::Lua,
            &[],
        )
        .unwrap();
    assert_eq!(results.len(), 2);
    assert!(results[1].is_nil());
    assert!(!runtime.interrupt_handle().is_requested());
}

#[test]
fn help_metadata_is_attached_to_actual_lua_functions_without_calling_them() {
    let runtime = Runtime::new().unwrap();
    let cli: Table = runtime
        .lua()
        .load("return require('fino.cli')")
        .eval()
        .unwrap();
    let parse: Function = cli.get("parse").unwrap();
    let repl: Table = runtime.lua().globals().get("repl").unwrap();
    let view: Table = repl
        .get::<Function>("help")
        .unwrap()
        .call(parse.clone())
        .unwrap();
    let help: String = view.get("text").unwrap();
    assert!(
        help.contains("spec argv") && help.contains("no printing or host exit"),
        "{help}"
    );
    assert_eq!(parse, cli.get::<Function>("parse").unwrap());
}
