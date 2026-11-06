use std::io::Write;
use std::process::{Command, Stdio};

use fino::presentation::{EditorDraft, ExternalEditor};

#[test]
fn saved_drafts_survive_drop_and_atomic_replacement_and_are_explicitly_discarded() {
    let draft = EditorDraft::create("(local café 21)\n").unwrap();
    let path = draft.path().to_owned();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    assert_eq!(draft.read().unwrap(), "(local café 21)\n");
    let mut replacement = tempfile::NamedTempFile::new_in(path.parent().unwrap()).unwrap();
    replacement.write_all(b"(+ 20 22)\n").unwrap();
    replacement.persist(&path).unwrap();
    assert_eq!(draft.read().unwrap(), "(+ 20 22)\n");
    draft.save("(error :keep-my-draft)\n").unwrap();
    drop(draft);
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "(error :keep-my-draft)\n"
    );
    std::fs::remove_file(path).unwrap();
    let draft = EditorDraft::create("42").unwrap();
    draft.discard().unwrap();
    draft.discard().unwrap();
    assert!(!draft.path().exists());
}

#[test]
fn editor_launch_failure_keeps_the_source_and_path() {
    let dir = tempfile::tempdir().unwrap();
    let draft = EditorDraft::create("(local retained 42)\n").unwrap();
    let editor = ExternalEditor::from_command(&shell_words::quote(
        &dir.path().join("missing editor").to_string_lossy(),
    ))
    .unwrap();
    assert!(editor.edit(&draft).is_err());
    assert_eq!(draft.read().unwrap(), "(local retained 42)\n");
    draft.discard().unwrap();
}

#[test]
fn piped_edit_commands_cannot_launch_a_process_or_consume_result_numbers() {
    let dir = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_fino"))
        .args(["--no-init", "--no-history"])
        .current_dir(dir.path())
        .env("VISUAL", "'malformed")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b",edit\n,edit last\n,edit draft\n42\n(v 1)\n,exit\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"42\n42\n");
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert_eq!(
        stderr.matches("requires an interactive terminal").count(),
        3,
        "{stderr}"
    );
    assert!(!stderr.contains("malformed"));
}
