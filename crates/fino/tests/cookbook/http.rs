//! A localhost HTTP server with canned replies, and a small client for scripts that serve.

use std::collections::BTreeMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde::Deserialize;

use super::harness::Content;

const IO_TIMEOUT: Duration = Duration::from_secs(30);

type Headers = BTreeMap<String, String>;

/// One canned reply. Replies for the same method and path are used in order,
/// and the last one answers any further request.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Route {
    path: String,
    #[serde(default = "get")]
    method: String,
    #[serde(default = "ok")]
    status: u16,
    #[serde(default)]
    headers: Headers,
    #[serde(default)]
    body: Content,
    #[serde(default)]
    delay_ms: u64,
    /// The request body the script must send.
    request_body: Option<Content>,
    /// Request headers the script must send, by lowercase name.
    #[serde(default)]
    request_headers: Headers,
}

/// One request to a script that serves HTTP.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    path: String,
    #[serde(default = "get")]
    method: String,
    #[serde(default)]
    headers: Headers,
    #[serde(default)]
    body: Content,
    #[serde(default = "ok")]
    status: u16,
    #[serde(default)]
    response: Content,
    /// Response headers the script must send, by lowercase name.
    #[serde(default)]
    response_headers: Headers,
}

fn get() -> String {
    "GET".into()
}

fn ok() -> u16 {
    200
}

struct Reply {
    method: String,
    path: String,
    status: u16,
    headers: Headers,
    body: Vec<u8>,
    delay: Duration,
    request_body: Option<Vec<u8>>,
    request_headers: Headers,
    used: bool,
}

#[derive(Default)]
struct State {
    replies: Vec<Reply>,
    problems: Vec<String>,
}

pub struct Server {
    address: SocketAddr,
    listener: Option<TcpListener>,
    state: Arc<Mutex<State>>,
}

impl Server {
    pub fn start() -> io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        Ok(Self {
            address: listener.local_addr()?,
            listener: Some(listener),
            state: Arc::default(),
        })
    }

    pub fn address(&self) -> String {
        self.address.to_string()
    }

    pub fn serve(
        &mut self,
        routes: &[Route],
        expand: &dyn Fn(&str) -> String,
    ) -> Result<(), String> {
        let expand_all = |headers: &Headers| -> Headers {
            headers
                .iter()
                .map(|(name, value)| (name.clone(), expand(value)))
                .collect()
        };
        let mut replies = Vec::new();
        for route in routes {
            replies.push(Reply {
                method: route.method.clone(),
                path: route.path.clone(),
                status: route.status,
                headers: expand_all(&route.headers),
                body: route.body.bytes(expand)?,
                delay: Duration::from_millis(route.delay_ms),
                request_body: match &route.request_body {
                    Some(content) => Some(content.bytes(expand)?),
                    None => None,
                },
                request_headers: expand_all(&route.request_headers),
                used: false,
            });
        }
        self.state.lock().unwrap().replies = replies;
        let listener = self.listener.take().expect("the server starts once");
        let state = Arc::clone(&self.state);
        // The accept loop ends when `finish` connects after dropping its state.
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                if Arc::strong_count(&state) == 1 {
                    break;
                }
                let state = Arc::clone(&state);
                thread::spawn(move || {
                    let _ = answer(stream, &state);
                });
            }
        });
        Ok(())
    }

    pub fn finish(self) -> Vec<String> {
        let mut problems = {
            let mut state = self.state.lock().unwrap();
            let unused: Vec<String> = state
                .replies
                .iter()
                .filter(|reply| !reply.used)
                .map(|reply| format!("the script never requested {} {}", reply.method, reply.path))
                .collect();
            let mut problems = std::mem::take(&mut state.problems);
            problems.extend(unused);
            problems
        };
        drop(self.state);
        let _ = TcpStream::connect(self.address);
        problems.dedup();
        problems
    }
}

fn read_message(stream: &TcpStream, head_only: bool) -> io::Result<(String, Headers, Vec<u8>)> {
    stream.set_read_timeout(Some(IO_TIMEOUT))?;
    let mut reader = BufReader::new(stream);
    let mut first = String::new();
    reader.read_line(&mut first)?;
    let mut headers = Headers::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.to_ascii_lowercase(), value.trim().to_owned());
        }
    }
    let mut body = Vec::new();
    if head_only {
        return Ok((first.trim_end().to_owned(), headers, body));
    }
    if let Some(length) = headers.get("content-length") {
        body.resize(length.parse().unwrap_or(0), 0);
        reader.read_exact(&mut body)?;
    } else if headers
        .get("transfer-encoding")
        .is_some_and(|value| value.eq_ignore_ascii_case("chunked"))
    {
        loop {
            let mut size = String::new();
            reader.read_line(&mut size)?;
            let size = usize::from_str_radix(size.trim(), 16).map_err(io::Error::other)?;
            let start = body.len();
            body.resize(start + size, 0);
            reader.read_exact(&mut body[start..])?;
            reader.read_line(&mut String::new())?;
            if size == 0 {
                break;
            }
        }
    } else if first.starts_with("HTTP/") {
        reader.read_to_end(&mut body)?;
    }
    Ok((first.trim_end().to_owned(), headers, body))
}

fn missing_header(expected: &Headers, found: &Headers) -> Option<String> {
    expected.iter().find_map(|(name, value)| {
        (found.get(name) != Some(value))
            .then(|| format!("header {name} is {:?}, expected {value:?}", found.get(name)))
    })
}

fn answer(mut stream: TcpStream, state: &Mutex<State>) -> io::Result<()> {
    let (first, headers, body) = read_message(&stream, false)?;
    if first.is_empty() {
        // The script only tried the port.
        return Ok(());
    }
    let mut parts = first.split(' ');
    let (method, path) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let (status, reply_headers, reply_body, delay) = {
        let mut state = state.lock().unwrap();
        let matching: Vec<usize> = (0..state.replies.len())
            .filter(|&index| {
                state.replies[index].method == method && state.replies[index].path == path
            })
            .collect();
        let chosen = matching
            .iter()
            .find(|&&index| !state.replies[index].used)
            .or(matching.last());
        if let Some(&index) = chosen {
            let reply = &mut state.replies[index];
            reply.used = true;
            let problem = match &reply.request_body {
                Some(expected) if *expected != body => Some(format!(
                    "body is {:?}, expected {:?}",
                    String::from_utf8_lossy(&body),
                    String::from_utf8_lossy(expected)
                )),
                _ => missing_header(&reply.request_headers, &headers),
            };
            let answer = (
                reply.status,
                reply.headers.clone(),
                reply.body.clone(),
                reply.delay,
            );
            if let Some(problem) = problem {
                state
                    .problems
                    .push(format!("request {method} {path}: {problem}"));
            }
            answer
        } else {
            state
                .problems
                .push(format!("the case has no reply for {method} {path}"));
            (404, Headers::new(), Vec::new(), Duration::ZERO)
        }
    };
    thread::sleep(delay);
    write!(stream, "HTTP/1.1 {status} Canned\r\n")?;
    for (name, value) in &reply_headers {
        write!(stream, "{name}: {value}\r\n")?;
    }
    if status != 204 && status != 304 {
        write!(stream, "content-length: {}\r\n", reply_body.len())?;
    }
    write!(stream, "connection: close\r\n\r\n")?;
    if method != "HEAD" {
        stream.write_all(&reply_body)?;
    }
    Ok(())
}

/// Sends each request in order and lists what differs from the expected replies.
pub fn send_all(
    address: &str,
    requests: &[Request],
    expand: &dyn Fn(&str) -> String,
) -> Vec<String> {
    let mut problems = Vec::new();
    for request in requests {
        if let Err(error) = send(address, request, expand) {
            problems.push(format!("{} {}: {error}", request.method, request.path));
        }
    }
    problems
}

fn send(address: &str, request: &Request, expand: &dyn Fn(&str) -> String) -> Result<(), String> {
    let text = |error: io::Error| error.to_string();
    let body = request.body.bytes(expand)?;
    let mut stream = TcpStream::connect(address).map_err(text)?;
    let mut head = format!(
        "{} {} HTTP/1.1\r\nhost: {address}\r\ncontent-length: {}\r\nconnection: close\r\n",
        request.method,
        request.path,
        body.len()
    );
    for (name, value) in &request.headers {
        head.push_str(&format!("{name}: {}\r\n", expand(value)));
    }
    stream
        .write_all(format!("{head}\r\n").as_bytes())
        .and_then(|()| stream.write_all(&body))
        .map_err(text)?;
    let (first, headers, body) = read_message(&stream, request.method == "HEAD").map_err(text)?;
    let status = first.split(' ').nth(1).unwrap_or("").to_owned();
    if status != request.status.to_string() {
        return Err(format!("status {status}, expected {}", request.status));
    }
    if let Some(problem) = missing_header(&request.response_headers, &headers) {
        return Err(problem);
    }
    let expected = request.response.bytes(expand)?;
    if body != expected {
        return Err(format!(
            "reply differs (- expected, + actual)\n{}",
            super::harness::diff(
                &String::from_utf8_lossy(&expected),
                &String::from_utf8_lossy(&body)
            )
        ));
    }
    Ok(())
}
