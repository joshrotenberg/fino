//! An embedded application with a cancellable native callback and live events.
use fino::{Runtime, terminal};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let runtime = Runtime::new()?;
    let interrupt = runtime.interrupt_handle();
    runtime.lua().globals().set(
        "pause",
        runtime.lua().create_function(move |_, seconds: f64| {
            if !seconds.is_finite() || !(0.0..=3600.0).contains(&seconds) {
                return Err(mlua::Error::external("pause needs seconds in 0..3600"));
            }
            let deadline = Instant::now() + Duration::from_secs_f64(seconds);
            while Instant::now() < deadline {
                interrupt.check()?;
                std::thread::sleep(Duration::from_millis(10));
            }
            Ok("finished")
        })?,
    )?;
    #[cfg(unix)]
    let interrupt = runtime.interrupt_handle();
    #[cfg(unix)]
    let signals = unsafe {
        signal_hook::low_level::register(signal_hook::consts::SIGINT, move || {
            // Only lock-free atomics, just as in the CLI.
            interrupt.request();
        })
    }?;
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = Arc::clone(&stop);
    let output = runtime.output();
    let flood = std::env::args().any(|arg| arg == "--flood");
    let events = std::thread::spawn(move || {
        let mut tick = 0;
        while !stopped.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(if flood { 1 } else { 250 }));
            if stopped.load(Ordering::Acquire) {
                break;
            }
            tick += 1;
            // This sample drops a tick on a full/detached sink. Applications
            // can instead keep a counter or retry through their own scheduler.
            let _ = output.emit(format!("[heartbeat] {tick}"));
        }
    });
    println!(
        "Live host: (pause 5), (while true), or type while heartbeats arrive. Ctrl-C interrupts."
    );
    let result = terminal::run(
        &runtime,
        terminal::Options {
            no_init: true,
            no_history: true,
            ..Default::default()
        },
    );
    stop.store(true, Ordering::Release);
    events.join().map_err(|_| "event producer panicked")?;
    #[cfg(unix)]
    signal_hook::low_level::unregister(signals);
    result
}
