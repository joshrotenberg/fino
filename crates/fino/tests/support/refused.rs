use std::{
    io,
    net::{SocketAddr, TcpStream},
    thread,
    time::{Duration, Instant},
};

/// Asserts that nothing listens at `address` any more.
///
/// A program that another test starts can hold a copy of the closed listener
/// for the moment between fork and exec, so a connection may still succeed at
/// first. A listener that stays open fails the test.
pub(crate) fn assert_refused(address: &SocketAddr) {
    let opened = Instant::now();
    loop {
        // Windows retries a refused connection for about two seconds before it
        // fails.
        match TcpStream::connect_timeout(address, Duration::from_secs(10)) {
            Ok(_) => assert!(
                opened.elapsed() < Duration::from_secs(1),
                "{address} still accepts connections"
            ),
            Err(error) => {
                assert_eq!(error.kind(), io::ErrorKind::ConnectionRefused, "{error}");
                return;
            }
        }
        // Slow enough not to fill the queue of a listener that stays open.
        thread::sleep(Duration::from_millis(20));
    }
}
