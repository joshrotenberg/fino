use fino::{Runtime, ScriptLanguage};

fn runtime(root: &std::path::Path) -> Runtime {
    let runtime = Runtime::new().unwrap();
    runtime
        .lua()
        .globals()
        .set("ROOT", root.to_str().unwrap())
        .unwrap();
    runtime
}

#[test]
fn explicit_directory_creation_errors_and_exact_returns_in_embedding() {
    let temp = tempfile::tempdir().unwrap();
    std::fs::write(temp.path().join("file"), b"retained").unwrap();
    let runtime = runtime(temp.path());
    let cwd = std::env::current_dir().unwrap();
    let results = runtime
        .run_source(
            br#"
        local fs = require('fino.fs')
        local ok, e = fs.mkdir(ROOT..'/missing/leaf')
        assert(ok == nil and e.kind == 'not-found' and e.operation == 'mkdir')
        assert(e.path == ROOT..'/missing/leaf' and e['os-code'] and #e.message > 0)
        assert(select('#',fs.mkdir(ROOT..'/single')) == 2)
        local ok, e = fs.mkdir(ROOT..'/single')
        assert(ok == nil and e.kind == 'already-exists')
        local ok, e = fs.mkdir(ROOT..'/single', {parents=true})
        assert(ok == true and e == nil)
        assert(select('#',fs.mkdir(ROOT..'/single')) == 2)
        local ok, e = fs.mkdir(ROOT..'/nested/leaf', {parents=true})
        assert(ok == true and e == nil)
        local ok, e = fs.mkdir(ROOT..'/file', {parents=true})
        assert(ok == nil and e.operation == 'mkdir' and e['os-code'])
        local ok, e = fs.mkdir(ROOT..'/file/leaf', {parents=true})
        assert(ok == nil and e.kind == 'not-directory')
        return fs.mkdir(ROOT..'/nested/leaf', {parents=true})
    "#,
            "embedded-mkdir",
            ScriptLanguage::Lua,
            &[],
        )
        .unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].as_boolean(), Some(true));
    assert!(results[1].is_nil());
    assert!(temp.path().join("single").is_dir());
    assert!(temp.path().join("nested/leaf").is_dir());
    assert!(!temp.path().join("missing").exists());
    assert_eq!(
        std::fs::read(temp.path().join("file")).unwrap(),
        b"retained"
    );
    assert_eq!(std::env::current_dir().unwrap(), cwd);
}

#[test]
fn all_arguments_validate_before_effects_without_metamethods() {
    let temp = tempfile::tempdir().unwrap();
    let runtime = runtime(temp.path());
    runtime
        .lua()
        .load(
            r#"
        local fs = require('fino.fs')
        local path = ROOT..'/never'
        for _, options in ipairs({true, 'x', {parents=1}, {parents='true'},
                                  {unknown=true}, {[1]=true}, {['parents\0']=true},
                                  {parents=true, mode=511}}) do
          assert(not pcall(fs.mkdir,path,options))
        end
        for _, path in ipairs({false,42,{},'', 'x\0', '\255'}) do
          assert(not pcall(fs.mkdir,path))
        end
        assert(not pcall(fs.mkdir))
        assert(not pcall(fs.mkdir,path,nil,'extra'))
        local mt = {__pairs=function() error('META_PAIRS') end,
                    __index=function() error('META_INDEX') end,
                    __len=function() error('META_LEN') end}
        assert(not pcall(fs.mkdir,setmetatable({},mt)))
        local ok,e=fs.mkdir(ROOT..'/raw/leaf',setmetatable({parents=true},mt))
        assert(ok == true and e == nil)
        assert(fs.mkdir(ROOT..'/nil-options',nil))
    "#,
        )
        .exec()
        .unwrap();
    assert!(!temp.path().join("never").exists());
    assert!(temp.path().join("raw/leaf").is_dir());
}

#[cfg(unix)]
#[test]
fn native_symlink_resolution_and_existing_permissions_are_preserved() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    std::fs::create_dir(root.join("real")).unwrap();
    std::fs::set_permissions(root.join("real"), std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::write(root.join("file"), b"retained").unwrap();
    symlink("real", root.join("dir-link")).unwrap();
    symlink("file", root.join("file-link")).unwrap();
    symlink("absent", root.join("dangling")).unwrap();
    runtime(root)
        .lua()
        .load(
            r#"
        local fs = require('fino.fs')
        local ok,e=fs.mkdir(ROOT..'/dir-link')
        assert(ok == nil and e.kind == 'already-exists')
        assert(fs.mkdir(ROOT..'/dir-link',{parents=true}))
        assert(fs.mkdir(ROOT..'/dir-link/child'))
        assert(fs.mkdir(ROOT..'/dir-link/nested/leaf',{parents=true}))
        for _, name in ipairs({'file-link','dangling'}) do
          local ok,e=fs.mkdir(ROOT..'/'..name,{parents=true})
          assert(ok == nil and e['os-code'] and e.path == ROOT..'/'..name)
        end
    "#,
        )
        .exec()
        .unwrap();
    assert!(root.join("real/child").is_dir());
    assert!(root.join("real/nested/leaf").is_dir());
    assert_eq!(
        std::fs::metadata(root.join("real"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
    assert!(
        std::fs::symlink_metadata(root.join("dangling"))
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert!(!root.join("absent").exists());
}
