// Standalone proof for process clean-up. std only: `rustc -O proof.rs && ./proof`.
use std::{sync::atomic::{AtomicI32, AtomicPtr, Ordering::Relaxed}, env, ffi::{CString, c_char, c_void}, fs::File, io::{self, BufRead, BufReader, Read}, os::fd::{AsRawFd, FromRawFd, OwnedFd},
    os::unix::process::CommandExt, process::{Command, Stdio}, ptr, thread, time::{Duration, Instant}};
unsafe extern "C" {
    fn fork() -> i32; fn pipe(fds: *mut i32) -> i32; fn fcntl(fd: i32, cmd: i32, ...) -> i32;
    fn close(fd: i32) -> i32; fn read(fd: i32, b: *mut c_void, n: usize) -> isize;
    fn write(fd: i32, b: *const c_void, n: usize) -> isize; fn _exit(c: i32) -> !;
    fn getpid() -> i32; fn setpgid(p: i32, g: i32) -> i32; fn kill(p: i32, s: i32) -> i32;
    fn signal(s: i32, h: usize) -> usize; fn usleep(us: u32) -> i32; fn waitpid(p: i32, st: *mut i32, o: i32) -> i32;
}
fn errno() -> i32 { io::Error::last_os_error().raw_os_error().unwrap() }
const ESRCH: i32 = 3; const EPERM: i32 = 1;

/// Kill until no member can still run. macOS says EPERM when only zombies are left.
fn kill_all(g: i32) -> u32 { let mut tries = 0; unsafe {
    while kill(-g, 9) == 0 && tries < 2000 { tries += 1; if cfg!(target_os = "linux") && tries > 50 { break } usleep(100); } } tries }

const SLOTS: usize = 65536;
static TABLE: AtomicPtr<AtomicI32> = AtomicPtr::new(ptr::null_mut());
unsafe extern "C" { fn mmap(a: *mut c_void, n: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut c_void; }
fn slot(i: usize) -> &'static AtomicI32 { unsafe { &*TABLE.load(Relaxed).add(i) } }
fn take() -> usize { (0..SLOTS).find(|&i| slot(i).compare_exchange(0, -1, Relaxed, Relaxed).is_ok()).unwrap() }
/// The table is shared memory. The pipe carries nothing: its end of file says that Fino,
/// and every child that has not reached exec yet, is gone.
fn guard() -> i32 { unsafe {
    let shared = mmap(ptr::null_mut(), SLOTS * 4, 3, 1 | if cfg!(target_os = "macos") { 0x1000 } else { 0x20 }, -1, 0);
    assert!(shared as isize != -1); TABLE.store(shared.cast(), Relaxed);
    let mut f = [0; 2]; assert_eq!(pipe(f.as_mut_ptr()), 0);
    fcntl(f[0], 2, 1); fcntl(f[1], 2, 1);
    if fork() == 0 {
        for s in 1..32 { if s != 9 && s != 17 && s != 19 { signal(s, 1); } }
        setpgid(0, 0);
        for fd in 0..256 { if fd != f[0] { close(fd); } }
        let mut b = 0u8;
        while read(f[0], (&raw mut b).cast(), 1) != 0 { if errno() != 4 { break } }
        let live = || (0..SLOTS).map(|i| slot(i).load(Relaxed)).filter(|g| *g > 0);
        for g in live() { kill(-g, 9); }
        for g in live() { kill_all(g); }
        _exit(0)
    }
    close(f[0]); f[1] } }
struct Launch { path: CString, argv: Vec<*const c_char>, envp: Vec<*const c_char>, fds: [i32; 3], slot: usize, error: i32, _own: Vec<CString> }
fn launch(argv: &[&str], fds: [i32; 3], slot: usize) -> Launch {
    let mut own: Vec<CString> = argv.iter().map(|a| CString::new(*a).unwrap()).collect(); let n = own.len();
    own.extend(env::vars().map(|(k, v)| CString::new(format!("{k}={v}")).unwrap()));
    let null = [ptr::null()];
    Launch { path: own[0].clone(), argv: own[..n].iter().map(|s| s.as_ptr()).chain(null).collect(),
        envp: own[n..].iter().map(|s| s.as_ptr()).chain(null).collect(), fds, slot, error: 0, _own: own } }

#[cfg(target_os = "linux")]
mod quick { use super::*;
    unsafe extern "C" { fn clone(f: extern "C" fn(*mut c_void) -> i32, stack: *mut c_void, flags: i32, arg: *mut c_void, ...) -> i32;
        fn pthread_sigmask(how: i32, set: *const u64, old: *mut u64) -> i32; fn dup2(a: i32, b: i32) -> i32;
        fn execve(p: *const c_char, a: *const *const c_char, e: *const *const c_char) -> i32; }
    extern "C" fn child(arg: *mut c_void) -> i32 { unsafe {
        let l = &mut *arg.cast::<Launch>();
        for s in 1..=64 { if s == 9 || s == 19 || s == 32 || s == 33 { continue } let old = signal(s, 0); if old == 1 && s != 13 { signal(s, 1); } }
        setpgid(0, 0);
        slot(l.slot).store(getpid(), Relaxed);
        for i in 0..3 { dup2(l.fds[i], i as i32); }
        let empty = [0u64; 16]; pthread_sigmask(2, empty.as_ptr(), ptr::null_mut());
        execve(l.path.as_ptr(), l.argv.as_ptr(), l.envp.as_ptr()); l.error = errno(); _exit(127) } }
    pub fn spawn(l: &mut Launch) -> i32 { unsafe {
        let mut stack = Vec::<u128>::with_capacity(4096); let all = [!0u64; 16]; let mut old = [0u64; 16];
        pthread_sigmask(2, all.as_ptr(), old.as_mut_ptr());
        let pid = clone(child, stack.as_mut_ptr().add(4096).cast(), 0x100 | 0x4000 | 17, (l as *mut Launch).cast());
        pthread_sigmask(2, old.as_ptr(), ptr::null_mut());
        assert!(pid > 0 && l.error == 0, "clone {pid} error {}", l.error); pid } }
}
#[cfg(target_os = "macos")]
mod quick { use super::*;
    type P = *mut c_void;
    unsafe extern "C" { fn posix_spawnattr_init(a: *mut P) -> i32; fn posix_spawnattr_setflags(a: *mut P, f: i16) -> i32; fn posix_spawnattr_setpgroup(a: *mut P, g: i32) -> i32;
        fn posix_spawnattr_setsigdefault(a: *mut P, s: *const u32) -> i32; fn posix_spawnattr_setsigmask(a: *mut P, s: *const u32) -> i32; fn posix_spawnattr_destroy(a: *mut P) -> i32;
        fn posix_spawn_file_actions_init(a: *mut P) -> i32; fn posix_spawn_file_actions_adddup2(a: *mut P, x: i32, y: i32) -> i32; fn posix_spawn_file_actions_destroy(a: *mut P) -> i32;
        fn posix_spawn(pid: *mut i32, p: *const c_char, fa: *const P, at: *const P, a: *const *const c_char, e: *const *const c_char) -> i32; }
    pub fn spawn(l: &mut Launch) -> i32 { unsafe {
        let (mut a, mut f): (P, P) = (ptr::null_mut(), ptr::null_mut());
        posix_spawnattr_init(&mut a); posix_spawn_file_actions_init(&mut f);
        // SETPGROUP | SETSIGDEF | SETSIGMASK. The kernel writes the child's ID into the shared table.
        assert_eq!(posix_spawnattr_setflags(&mut a, 0x2 | 0x4 | 0x8), 0);
        posix_spawnattr_setpgroup(&mut a, 0); let pipe = 1u32 << 12; posix_spawnattr_setsigdefault(&mut a, &pipe);
        let none = 0u32; posix_spawnattr_setsigmask(&mut a, &none);
        for i in 0..3 { posix_spawn_file_actions_adddup2(&mut f, l.fds[i], i as i32); }
        let id = slot(l.slot); let e = posix_spawn(id.as_ptr(), l.path.as_ptr(), &f, &a, l.argv.as_ptr(), l.envp.as_ptr());
        assert_eq!(e, 0); posix_spawnattr_destroy(&mut a); posix_spawn_file_actions_destroy(&mut f);
        id.load(Relaxed) } }
}

fn piped() -> (OwnedFd, OwnedFd) { unsafe { let mut f = [0; 2]; pipe(f.as_mut_ptr()); fcntl(f[0], 2, 1); fcntl(f[1], 2, 1); (OwnedFd::from_raw_fd(f[0]), OwnedFd::from_raw_fd(f[1])) } }
/// Returns the child's ID and its slot.
fn start(mode: &str, argv: &[&str]) -> (i32, usize) {
    let at = take();
    if mode == "quick" {
        let null = File::options().read(true).write(true).open("/dev/null").unwrap(); let (o, e) = (piped(), piped());
        return (quick::spawn(&mut launch(argv, [null.as_raw_fd(), o.1.as_raw_fd(), e.1.as_raw_fd()], at)), at);
    }
    let mut c = Command::new(argv[0]); c.args(&argv[1..]).process_group(0).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    if mode == "hook" { unsafe { c.pre_exec(move || { slot(at).store(getpid(), Relaxed); Ok(()) }); } }
    let pid = c.spawn().unwrap().id() as i32;
    if mode == "after" { slot(at).store(pid, Relaxed); }
    (pid, at)
}
fn reap(p: i32) { unsafe { let mut s = 0; while waitpid(p, &mut s, 0) < 0 && errno() == 4 {} } }

const SLEEP: &str = "98765";
fn sleepers() -> Vec<(i32, String)> { let o = Command::new("ps").args(["-axo", "pid=,stat=,args="]).output().unwrap();
    String::from_utf8_lossy(&o.stdout).lines().filter(|l| { let w: Vec<_> = l.split_whitespace().collect(); w.len() == 4 && w[2] == "/bin/sleep" && w[3] == SLEEP && !w[1].starts_with('Z') })
        .map(|l| (l.split_whitespace().next().unwrap().parse().unwrap(), l.trim().to_owned())).collect() }

fn bench() {
    let mut heaps: Vec<Vec<u8>> = vec![]; let mut have = 0;
    for mb in [0usize, 30, 200] {
        heaps.push(vec![1u8; (mb - have) << 20]); have = mb;
        let t = Instant::now(); let g = guard(); let took = t.elapsed();
        let modes = ["plain", "after", "hook", "quick"]; let n = 300; let mut t = vec![vec![]; 4];
        for i in 0..n { for k in 0..4 { let m = (i + k) % 4; let s = Instant::now(); let (p, at) = start(modes[m], &["/usr/bin/true"]); reap(p); slot(at).store(0, Relaxed); t[m].push(s.elapsed()); } }
        print!("bench heap={mb}MB guard_start={took:?}");
        for m in 0..4 { t[m].sort(); print!("  {}={:?}/{:?}", modes[m], t[m][n / 2], t[m][n * 9 / 10]); }
        println!(); unsafe { close(g); }
    }
}
fn leaks(mode: &str, trials: u32) {
    let exe = env::current_exe().unwrap(); let mut left = 0; let mut seen = String::new(); let mut rng = 0x9E37_79B9u32;
    for _ in 0..trials {
        let mut v = Command::new(&exe).args(["victim", mode]).stdin(Stdio::null()).stdout(Stdio::piped()).process_group(0).spawn().unwrap();
        let mut out = BufReader::new(v.stdout.take().unwrap()); let mut l = String::new(); out.read_line(&mut l).unwrap();
        rng ^= rng << 13; rng ^= rng >> 17; rng ^= rng << 5;
        let stop = Instant::now() + Duration::from_micros((rng % 6000) as u64); while Instant::now() < stop {}
        v.kill().unwrap(); v.wait().unwrap(); thread::sleep(Duration::from_millis(60));
        let s = sleepers(); if !s.is_empty() { thread::sleep(Duration::from_millis(500)); }
        for (p, line) in sleepers() { left += 1; seen = line; unsafe { kill(-p, 9); kill(p, 9); } }
    }
    println!("sigkill mode={mode} trials={trials} children_left={left} {seen}");
}
// A shell is about to start a background program when its group is killed.
fn race(retry: bool, trials: u32) {
    let mut left = 0; let mut most = 0;
    for i in 0..trials {
        let mut c = Command::new("/bin/sh").args(["-c", &format!("(printf r; /bin/sleep {SLEEP}; printf x) & wait")]).process_group(0).stdin(Stdio::null()).stdout(Stdio::piped()).spawn().unwrap();
        let mut b = [0]; let mut out = c.stdout.take().unwrap(); out.read_exact(&mut b).unwrap();
        let stop = Instant::now() + Duration::from_micros((i % 40) as u64 * 15); while Instant::now() < stop {}
        let g = c.id() as i32;
        if retry { most = most.max(kill_all(g)); } else { unsafe { kill(-g, 9); } }
        c.wait().unwrap();
        // EOF means every writer has gone.
        let fd = out.as_raw_fd(); unsafe { let fl = fcntl(fd, 3); fcntl(fd, 4, fl | if cfg!(target_os = "macos") { 4 } else { 0x800 }); }
        let stop = Instant::now() + Duration::from_millis(1000); let mut open = true;
        while open && Instant::now() < stop { match out.read(&mut b) { Ok(0) => open = false, _ => thread::sleep(Duration::from_micros(200)) } }
        if open { left += 1; for (p, _) in sleepers() { unsafe { kill(p, 9); } } }
    }
    println!("group kill during fork retry={retry} trials={trials} survivors={left} most_kills={most}");
}
fn main() {
    let a: Vec<String> = env::args().collect();
    if a.get(1).is_some_and(|x| x == "victim") {
        guard(); println!("ready");
        loop { start(&a[2], &["/bin/sleep", SLEEP]); if a[2] == "none" { thread::sleep(Duration::from_millis(1)); } thread::sleep(Duration::from_micros(1)); }
    }
    println!("os={} arch={}", env::consts::OS, env::consts::ARCH);
    let n = a.get(1).and_then(|x| x.parse().ok()).unwrap_or(150);
    bench();
    for m in ["after", "hook", "quick"] { leaks(m, if m == "after" { n / 5 } else { n }); }
    race(false, n * 3); race(true, n * 3);
}
