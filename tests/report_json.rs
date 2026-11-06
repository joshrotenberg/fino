use std::path::Path;

use fino::Runtime;

fn runtime() -> (Runtime, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("notes.txt");
    std::fs::write(&input, b"one two\n").unwrap();
    let runtime = Runtime::new().unwrap();
    runtime
        .lua()
        .globals()
        .set("input", input.to_str().unwrap())
        .unwrap();
    let module = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/report/summary.fnl");
    let module = runtime.run_file(&module, &[]).unwrap();
    runtime
        .lua()
        .globals()
        .set("summary", module[0].clone())
        .unwrap();
    (runtime, dir)
}

#[test]
fn report_snapshots_are_detached_raw_and_json_remains_lazy() {
    let (runtime, _dir) = runtime();
    runtime
        .lua()
        .load(
            r#"
        assert(package.loaded['fino.json'] == nil)
        local w = summary.report({input, input})
        local rows = w.files
        rows[1].words = 7
        rows[1].helper = function() error('NO_HELPERS') end
        w.handle = io.stdout
        local snapshot = w.data()
        assert(snapshot.files ~= rows and snapshot.files[1] ~= rows[1])
        assert(snapshot.files[1].words == 7 and snapshot.totals.words == 4)
        assert(snapshot.files[1].helper == nil and snapshot.handle == nil)
        snapshot.files[1].words = 100
        assert(rows[1].words == 7 and w.words == 4)
        assert(w.format():find('TOTAL:',1,true))
        assert(package.loaded['fino.json'] == nil)
        local getters = 0
        local meta = {__index=function() getters=getters+1; error('GETTER') end,
                      __pairs=function() error('PAIRS') end,
                      __len=function() error('LEN') end}
        setmetatable(w,meta); setmetatable(rows,meta); setmetatable(rows[1],meta)
        assert(w.data().files[1].words == 7)
        rows[1].bytes = nil
        local ok,e = pcall(w.data)
        assert(not ok and e:find('requires numeric bytes',1,true) and getters == 0)
        rows[1].bytes = 8
        rows[1].file = false
        assert(not pcall(w.data))
        rows[1].file = input
        rows[3]=rows[2]; rows[2]=nil
        assert(not pcall(w.data))
        rows[2]=rows[3]; rows[3]=nil; rows.extra=true
        assert(not pcall(w.data))
        rows.extra=nil
        assert(w.data().totals.words == 4)
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
fn report_json_encodes_current_plain_values_and_returns_encoding_failures() {
    let (runtime, _dir) = runtime();
    runtime
        .lua()
        .load(
            r#"
        local w = summary.report({input})
        w.files[1].words=7
        local text,e=w.json()
        assert(text and e == nil and select('#',w.json()) == 2)
        local j=require('fino.json')
        local d,f=j.decode(text)
        assert(not f and d.files[1].words==7 and d.totals.words==2)
        assert(d.files[1].file==input and d.refresh==nil and d.file==nil)
        assert(w.refresh()==w and w.words==7)
        w.files[1].file=string.char(255)
        local value,failure=w.json()
        assert(value==nil and failure.kind=='encode' and failure.message:find('UTF'))
        assert(w.files[1].file==string.char(255))
        w.files[1].file=input; w.words=9007199254740992
        value,failure=w.json()
        assert(value==nil and failure.kind=='encode')
        w.files={}; w.refresh()
        text,e=w.json()
        assert(text and e==nil and text:find('"files":[]',1,true))
        assert(w.files[0]==nil and next(w.files)==nil)
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
fn report_entry_finishes_encoding_before_output_and_checks_write_and_flush() {
    for format in ["text", "json"] {
        for phase in ["success", "encode", "write", "flush"] {
            if format == "text" && phase == "encode" {
                continue;
            }
            let runtime = Runtime::new().unwrap();
            let lua = runtime.lua();
            lua.globals().set("phase", phase).unwrap();
            lua.load(
                r#"
                writes,flushes=0,0
                workspace_value={}
                workspace_value.format=function() return 'PAYLOAD' end
                workspace_value.json=function()
                  if phase=='encode' then return nil,{message='ENCODING_FAILED'} end
                  return 'PAYLOAD',nil
                end
                package.preload['report.summary']=function()
                  return {report=function() return workspace_value end}
                end
                io.stdout={write=function(self,text,newline)
                  writes=writes+1
                  assert(text=='PAYLOAD' and newline=='\n')
                  if phase=='write' then return nil,'WRITE_FAILED' end
                  return self
                end,flush=function()
                  flushes=flushes+1
                  if phase=='flush' then return nil,'FLUSH_FAILED' end
                  return true
                end}
            "#,
            )
            .exec()
            .unwrap();
            let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/summarize.fnl");
            let result =
                runtime.run_file(&script, &[format!("--format={format}"), "unused".into()]);
            if phase == "success" {
                let values = result.unwrap();
                assert_eq!(values.len(), 1);
                lua.globals().set("returned", values[0].clone()).unwrap();
                lua.load("assert(returned==workspace_value and writes==1 and flushes==1)")
                    .exec()
                    .unwrap();
            } else {
                let error = result.unwrap_err().to_string();
                let expected = match phase {
                    "encode" => "ENCODING_FAILED",
                    "write" => "WRITE_FAILED",
                    _ => "FLUSH_FAILED",
                };
                assert!(error.contains(expected), "{error}");
                let counts: (u32, u32) = lua.load("return writes,flushes").eval().unwrap();
                assert_eq!(
                    counts,
                    match phase {
                        "encode" => (0, 0),
                        "write" => (1, 0),
                        _ => (1, 1),
                    }
                );
            }
        }
    }
}
