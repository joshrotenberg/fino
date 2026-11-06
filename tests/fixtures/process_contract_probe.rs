//! Standalone design probe, not the Fino process implementation.
//! Build/run instructions and the observations it supports are in docs/process.md.
use std::env;
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;

const SIZE: usize = 256 * 1024;

fn child(mode: &str, args: &[String]) -> io::Result<()> {
    match mode {
        "args" => {
            let mut out = io::stdout().lock();
            for value in args {
                out.write_all(&(value.len() as u64).to_le_bytes())?;
                out.write_all(value.as_bytes())?;
            }
        }
        "context" => {
            println!("{}", env::current_dir()?.display());
            println!("{}", env::var("FINO_PROCESS_DESIGN_VALUE").unwrap());
            println!("{}", env::var_os("FINO_PROCESS_DESIGN_REMOVE").is_none());
        }
        "bytes" => {
            let bytes: Vec<u8> = (0..SIZE).map(|n| n as u8).collect();
            io::stdout().write_all(&bytes)?;
            io::stderr().write_all(&bytes)?;
            let mut input = Vec::new();
            io::stdin().read_to_end(&mut input)?;
            assert_eq!(input, bytes);
            io::stdout().write_all(&(input.len() as u64).to_le_bytes())?;
        }
        "exit" => std::process::exit(7),
        "wait" => {
            println!("READY");
            io::stdout().flush()?;
            let mut input = Vec::new();
            io::stdin().read_to_end(&mut input)?;
        }
        "descendant" => {
            let mut release = [0];
            io::stdin().read_exact(&mut release)?;
            println!("DESCENDANT");
        }
        "root" => {
            // Default inherited stdout deliberately survives the direct child.
            // This descendant exits by itself; no detached long-lived fixture.
            let _descendant = command("descendant").spawn()?;
            println!("ROOT");
        }
        _ => panic!("unknown child mode"),
    }
    Ok(())
}

fn command(mode: &str) -> Command {
    let mut command = Command::new(env::current_exe().unwrap());
    command.args(["--child", mode]);
    command
}

fn probe(root: &Path) -> io::Result<()> {
    let args = [
        "two words",
        "",
        "$(touch NEVER)",
        "*.fnl",
        ";",
        "'quoted'",
        "café",
    ];
    let output = command("args").args(args).current_dir(root).output()?;
    assert!(output.status.success());
    let expected: Vec<u8> = args
        .iter()
        .flat_map(|s| (s.len() as u64).to_le_bytes().into_iter().chain(s.bytes()))
        .collect();
    assert_eq!(output.stdout, expected);
    assert!(!root.join("NEVER").exists());
    println!("PASS literal argv, empty/Unicode arguments; no shell expansion");

    let before_dir = env::current_dir()?;
    let before_value = env::var_os("FINO_PROCESS_DESIGN_VALUE");
    let before_remove = env::var_os("FINO_PROCESS_DESIGN_REMOVE");
    let output = command("context")
        .current_dir(root)
        .env("FINO_PROCESS_DESIGN_VALUE", "child only")
        .env_remove("FINO_PROCESS_DESIGN_REMOVE")
        .output()?;
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!("{}\nchild only\ntrue\n", root.canonicalize()?.display())
    );
    assert_eq!(env::current_dir()?, before_dir);
    assert_eq!(env::var_os("FINO_PROCESS_DESIGN_VALUE"), before_value);
    assert_eq!(env::var_os("FINO_PROCESS_DESIGN_REMOVE"), before_remove);
    println!("PASS child cwd/env isolation");

    let mut child = command("bytes")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut stdin = child.stdin.take().unwrap();
    let writer = thread::spawn(move || {
        let bytes: Vec<u8> = (0..SIZE).map(|n| n as u8).collect();
        stdin.write_all(&bytes)
    });
    // The probe uses std's concurrent drain; the planned binding needs a
    // cancellable bounded pump rather than unbounded wait_with_output.
    let output = child.wait_with_output()?;
    writer.join().unwrap()?;
    assert!(output.status.success());
    let bytes: Vec<u8> = (0..SIZE).map(|n| n as u8).collect();
    assert_eq!(output.stderr, bytes);
    assert_eq!(&output.stdout[..SIZE], bytes);
    assert_eq!(&output.stdout[SIZE..], (SIZE as u64).to_le_bytes());
    println!("PASS simultaneous 256 KiB stdin/stdout/stderr including NUL and non-UTF8");

    let missing = root.join("missing-executable");
    assert_eq!(
        Command::new(missing).spawn().unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
    assert_eq!(command("exit").status()?.code(), Some(7));
    println!("PASS spawn failure differs from exit 7");

    #[cfg(unix)]
    {
        use std::io::{BufRead, BufReader};
        use std::os::unix::process::{CommandExt, ExitStatusExt};
        let mut child = command("wait")
            .process_group(0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut ready = String::new();
        BufReader::new(child.stdout.take().unwrap()).read_line(&mut ready)?;
        assert_eq!(ready, "READY\n");
        child.kill()?;
        let status = child.wait()?;
        assert_eq!(status.code(), None);
        assert_eq!(status.signal(), Some(9));
        println!("PASS separate process-group spawn; direct-child kill/reap reports signal 9");
    }

    let mut child = command("root")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut release = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap();
    assert!(child.wait()?.success());
    // Reaping the root did not close the descendant's inherited write end.
    // Only release the descendant after root reaping; no timing assumption.
    release.write_all(b"x")?;
    drop(release);
    let mut text = String::new();
    stdout.read_to_string(&mut text)?;
    assert_eq!(text, "ROOT\nDESCENDANT\n");
    println!("PASS direct-child reaping and inherited-pipe EOF are separate events");
    Ok(())
}

fn main() -> io::Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.first().is_some_and(|arg| arg == "--child") {
        child(&args[1], &args[2..])
    } else {
        probe(Path::new(
            args.first().expect("fixture directory argument required"),
        ))
    }
}
