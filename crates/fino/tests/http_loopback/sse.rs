use super::*;

const TRANSCRIPT: &str = concat!(
    "SSE parsed split events, retained fields, and discarded the incomplete event\n",
    "SSE deadline closed the live response\n",
    "SSE scope cancellation closed the live response\n",
    "SSE resumed after cancelling only the reader\n",
    "SSE rejected invalid responses and opened a follow-up in the same VM\n",
);
const CHUNKED: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Type: Text/Event-Stream; charset=utf-8\r\nTransfer-Encoding: chunked\r\n\r\n";

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/sse-loopback.luau")
}

fn chunk(stream: &mut TcpStream, data: &[u8]) -> io::Result<()> {
    let mut frame = format!("{:x}\r\n", data.len()).into_bytes();
    frame.extend_from_slice(data);
    frame.extend_from_slice(b"\r\n");
    stream.write_all(&frame)
}

fn expect_disconnect(stream: &mut BufReader<TcpStream>) -> io::Result<()> {
    match stream.read(&mut [0; 1]) {
        Ok(0) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::ConnectionReset => Ok(()),
        result => panic!("SSE client stayed connected: {result:?}"),
    }
}

fn peer() -> io::Result<(String, JoinHandle<io::Result<()>>)> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let url = format!("http://{}", listener.local_addr()?);
    let handle = thread::spawn(move || {
        for path in [
            "/events",
            "/deadline",
            "/cancel",
            "/bad-type",
            "/bad-encoding",
            "/bad-status",
            "/stop",
            "/oversize",
            "/followup",
        ] {
            let socket = accept(&listener)?;
            socket.set_nonblocking(false)?;
            socket.set_read_timeout(Some(Duration::from_secs(5)))?;
            socket.set_write_timeout(Some(Duration::from_secs(5)))?;
            let mut client = BufReader::new(socket);
            let mut line = String::new();
            client.read_line(&mut line)?;
            assert_eq!(line, format!("GET {path} HTTP/1.1\r\n"));
            let mut headers = Vec::new();
            loop {
                line.clear();
                if client.read_line(&mut line)? == 0 {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
                if line == "\r\n" {
                    break;
                }
                headers.push(line.trim_end().to_ascii_lowercase());
            }
            let accepts: Vec<_> = headers
                .iter()
                .filter(|header| header.starts_with("accept:"))
                .collect();
            if path == "/followup" {
                assert_eq!(accepts, ["accept: text/event-stream, application/json"]);
                assert!(headers.iter().any(|header| header == "last-event-id: 7"));
            } else {
                assert_eq!(accepts, ["accept: text/event-stream"]);
            }

            match path {
                "/events" => {
                    client.get_mut().write_all(CHUNKED)?;
                    for data in [
                        b"\xef".as_slice(),
                        b"\xbb",
                        b"\xbf: heartbeat\r",
                        b"\n",
                        b"retry: 125\r\nid: 7\n\nevent: discarded\n\nevent: update\r",
                        b"\ndata: alpha\r",
                        b"\ndata: \xce",
                        b"\xbb\r",
                        b"data: \xf0\x28\x8c\x28\r",
                        b"\r",
                        b"retry: +5\nid: a\0b\ndata\n\n",
                        b"id:\r\nretry: 200\n\ndata:  space:colon\n\n",
                        b"id: pending\nretry: 333\ndata: incomplete",
                    ] {
                        chunk(client.get_mut(), data)?;
                    }
                    client.get_mut().write_all(b"0\r\n\r\n")?;
                }
                "/deadline" | "/cancel" => {
                    client.get_mut().write_all(CHUNKED)?;
                    chunk(client.get_mut(), b"data: started\n\ndata: never complete")?;
                    expect_disconnect(&mut client)?;
                }
                "/bad-type" => {
                    client.get_mut().write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nTransfer-Encoding: chunked\r\n\r\n")?;
                    expect_disconnect(&mut client)?;
                }
                "/bad-encoding" => {
                    client.get_mut().write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Encoding: gzip\r\nTransfer-Encoding: chunked\r\n\r\n")?;
                    expect_disconnect(&mut client)?;
                }
                "/bad-status" => {
                    client.get_mut().write_all(b"HTTP/1.1 503 Unavailable\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n")?;
                    expect_disconnect(&mut client)?;
                }
                "/stop" => client
                    .get_mut()
                    .write_all(b"HTTP/1.1 204 No Content\r\n\r\n")?,
                "/oversize" => {
                    client.get_mut().write_all(CHUNKED)?;
                    let line = [b'a'; 16 * 1024];
                    for _ in 0..64 {
                        chunk(client.get_mut(), &line)?;
                    }
                    chunk(client.get_mut(), b"a")?;
                    expect_disconnect(&mut client)?;
                }
                "/followup" => {
                    client.get_mut().write_all(CHUNKED)?;
                    chunk(client.get_mut(), b"id: 8\rdata: next\r\r")?;
                    expect_disconnect(&mut client)?;
                }
                _ => unreachable!(),
            }
        }
        Ok(())
    });
    Ok((url, handle))
}

#[test]
fn cli_checks_and_runs_the_split_sse_fixture() -> io::Result<()> {
    let cli = env!("CARGO_BIN_EXE_fino");
    let entry = fixture();
    let checked = Command::new(cli).arg("check").arg(&entry).output()?;
    assert!(checked.status.success(), "{checked:?}");
    let (url, worker) = peer()?;
    let output = Command::new(cli).arg(entry).arg(url).output()?;
    let closed = worker.join();
    assert!(output.status.success(), "{output:?}");
    closed.unwrap()?;
    assert_eq!(lf(&output.stdout), TRANSCRIPT.as_bytes());
    Ok(())
}

#[test]
fn embedded_sse_uses_the_same_http_grant_and_fixture_in_one_vm() -> mlua::Result<()> {
    let lua = Lua::new();
    let ctx = fino::standard_context(&lua, InterruptHandle::default())?;
    let Entry::Script(run) = fino::load_entry(&lua, &fixture())? else {
        panic!("expected an SSE script");
    };
    let (url, worker) = peer()?;
    let args = lua.create_sequence_from([url])?;
    let missing = run.call::<()>((&ctx, &args)).unwrap_err();
    assert!(
        missing.to_string().contains("host does not provide HTTP"),
        "{missing}"
    );
    fino::install_http(&lua, &ctx)?;
    let transcript = Rc::new(RefCell::new(String::new()));
    let observed = transcript.clone();
    lua.globals().raw_set(
        "print",
        lua.create_function(move |_, line: String| {
            let mut output = observed.borrow_mut();
            output.push_str(&line);
            output.push('\n');
            Ok(())
        })?,
    )?;
    let result = run.call::<()>((ctx, args));
    let closed = worker.join();
    result?;
    closed.unwrap()?;
    assert_eq!(&*transcript.borrow(), TRANSCRIPT);
    Ok(())
}
