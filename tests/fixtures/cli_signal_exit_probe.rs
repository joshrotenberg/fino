// Qualify the pinned signal-safe exit primitive, independently of CLI policy.
use std::io::{self, Write};
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let mode = args.next().ok_or("expected mode")?;
    let ready = PathBuf::from(args.next().ok_or("expected ready path")?);
    // SAFETY: the pinned exit primitive invokes libc::_exit directly.
    let registration = unsafe {
        signal_hook::low_level::register(signal_hook::consts::SIGINT, || {
            signal_hook::low_level::exit(130);
        })
    }?;
    if mode == "unregistered" {
        assert!(signal_hook::low_level::unregister(registration));
        let mut action = std::mem::MaybeUninit::<libc::sigaction>::uninit();
        // SAFETY: a null new action queries the initialized kernel disposition.
        let result =
            unsafe { libc::sigaction(libc::SIGINT, std::ptr::null(), action.as_mut_ptr()) };
        if result != 0 {
            return Err(io::Error::last_os_error().into());
        }
        // SAFETY: successful sigaction initialized this value.
        let action = unsafe { action.assume_init() };
        assert_ne!(action.sa_sigaction, libc::SIG_DFL);
        assert_ne!(action.sa_sigaction, libc::SIG_IGN);
        std::fs::write(ready, b"handler-retained")?;
        let mut line = String::new();
        io::stdin().read_line(&mut line)?;
        return Ok(());
    }
    if mode == "buffered" {
        io::stdout().write_all(b"buffered bytes")?;
        std::fs::write(ready, b"ready")?;
        let mut line = String::new();
        io::stdin().read_line(&mut line)?;
        return Err("buffered idle read unexpectedly completed".into());
    }
    if mode == "idle" {
        std::fs::write(ready, b"ready")?;
        let mut line = String::new();
        io::stdin().read_line(&mut line)?;
        return Err("idle read unexpectedly completed".into());
    }
    let worker = std::thread::spawn(move || -> io::Result<()> {
        let data = vec![b'x'; 6_000_000];
        let mut writer: Box<dyn Write> = match mode.as_str() {
            "stdout" => Box::new(io::stdout().lock()),
            "stderr" => Box::new(io::stderr().lock()),
            _ => return Err(io::Error::other("unexpected mode")),
        };
        std::fs::write(ready, b"ready")?;
        writer.write_all(&data)?;
        writer.flush()
    });
    worker.join().map_err(|_| "worker panicked")??;
    Err("writer unexpectedly completed without a reader".into())
}
