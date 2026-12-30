//! Incremental parsing of one HTTP/1.x request in a connection's buffer.

use std::mem::MaybeUninit;

use hyper::StatusCode;

use super::REQUEST_LIMIT;

const MAX_FIELDS: usize = 100;
// The longest request target, as in the earlier hyper-based listener.
const TARGET_LIMIT: usize = u16::MAX as usize - 1;
// The limits of the earlier listener on what surrounds a chunked body: one
// line of its framing, the extensions of all its chunks, and its trailer.
const LINE_LIMIT: usize = 16 * 1024;
const EXTENSION_LIMIT: usize = 16 * 1024;
const TRAILER_LIMIT: usize = 16 * 1024;

/// A byte range relative to the start of the request.
type Span = (u32, u32);

fn span(buffer: &[u8], part: &[u8]) -> Span {
    let start = part.as_ptr() as usize - buffer.as_ptr() as usize;
    (start as u32, (start + part.len()) as u32)
}

fn slice(request: &[u8], span: Span) -> &[u8] {
    &request[span.0 as usize..span.1 as usize]
}

pub(super) enum Progress {
    /// More input is needed.
    Partial,
    Complete,
    /// The request is rejected with this status.
    Invalid(StatusCode),
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(super) enum Framing {
    #[default]
    None,
    Length(usize),
    Chunked,
}

impl Framing {
    pub(super) fn is_empty(self) -> bool {
        matches!(self, Self::None | Self::Length(0))
    }
}

#[derive(Default)]
pub(super) struct Head {
    method: Span,
    target: Span,
    /// The target as the URI parser writes it, unless it is a plain path.
    uri: Option<String>,
    pub(super) fields: Vec<(Span, Span)>,
    /// Bytes from the start of the request through the blank line.
    pub(super) length: usize,
    /// The minor HTTP version, 0 or 1.
    pub(super) version: u8,
    pub(super) keep_alive: bool,
    pub(super) framing: Framing,
    pub(super) expects_continue: bool,
    pub(super) is_head: bool,
}

fn tokens(value: &[u8]) -> impl Iterator<Item = &[u8]> {
    value.split(|&byte| byte == b',').map(<[u8]>::trim_ascii)
}

fn decimal(value: &[u8]) -> Option<usize> {
    if value.is_empty() || value.len() > 18 || !value.iter().all(u8::is_ascii_digit) {
        return None;
    }
    Some(
        value
            .iter()
            .fold(0, |total, digit| total * 10 + usize::from(*digit - b'0')),
    )
}

/// Bytes the URI parser accepts both in a path and in a query: letters,
/// digits and the punctuation of an ordinary target.
const PLAIN_TARGET: [bool; 256] = {
    let mut plain = [false; 256];
    let mut byte = 0;
    while byte < 256 {
        plain[byte] = (byte as u8).is_ascii_alphanumeric()
            || matches!(
                byte as u8,
                b'/' | b'?'
                    | b'-'
                    | b'.'
                    | b'_'
                    | b'~'
                    | b'%'
                    | b'!'
                    | b'$'
                    | b'&'
                    | b'\''
                    | b'('
                    | b')'
                    | b'*'
                    | b'+'
                    | b','
                    | b';'
                    | b'='
                    | b':'
                    | b'@'
            );
        byte += 1;
    }
    plain
};

/// Whether `target` is a path, with or without a query, that the URI parser
/// is known to accept. Any other target is given to the parser to judge.
fn plain_target(target: &[u8]) -> bool {
    target.first() == Some(&b'/') && target.iter().all(|&byte| PLAIN_TARGET[byte as usize])
}

impl Head {
    /// Parse the head at the start of `buffer`. `scanned` remembers how far
    /// earlier calls searched for the blank line that ends it, so a peer that
    /// sends a byte at a time costs one pass over its head.
    pub(super) fn parse(&mut self, buffer: &mut [u8], scanned: &mut usize) -> Progress {
        let from = scanned.saturating_sub(2);
        // A request without a body ends with its blank line, which is the
        // usual case and needs no search.
        let ends = buffer.ends_with(b"\n\r\n")
            || buffer.ends_with(b"\n\n")
            || buffer[from..].windows(2).enumerate().any(|(at, pair)| {
                pair[0] == b'\n'
                    && (pair[1] == b'\n'
                        || (pair[1] == b'\r' && buffer.get(from + at + 2) == Some(&b'\n')))
            });
        *scanned = buffer.len();
        if !ends {
            return Progress::Partial;
        }

        let mut storage = [const { MaybeUninit::<httparse::Header<'_>>::uninit() }; MAX_FIELDS];
        let mut request = httparse::Request::new(&mut []);
        let length = match request.parse_with_uninit_headers(buffer, &mut storage) {
            Ok(httparse::Status::Complete(length)) => length,
            // Blank lines may precede the request line.
            Ok(httparse::Status::Partial) => return Progress::Partial,
            Err(httparse::Error::TooManyHeaders) => {
                return Progress::Invalid(StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE);
            }
            Err(_) => return Progress::Invalid(StatusCode::BAD_REQUEST),
        };
        let (Some(method), Some(target), Some(version)) =
            (request.method, request.path, request.version)
        else {
            return Progress::Invalid(StatusCode::BAD_REQUEST);
        };
        // The earlier listener parsed the target as a URI, refused one it
        // could not hold or could not parse, and handed on what it had
        // parsed, which leaves out a fragment.
        if target.len() > TARGET_LIMIT {
            return Progress::Invalid(StatusCode::URI_TOO_LONG);
        }
        self.uri = None;
        if !plain_target(target.as_bytes()) {
            let Ok(uri) = hyper::Uri::try_from(target.as_bytes()) else {
                return Progress::Invalid(StatusCode::BAD_REQUEST);
            };
            self.uri = Some(uri.to_string());
        }
        self.method = span(buffer, method.as_bytes());
        self.target = span(buffer, target.as_bytes());
        self.version = version;
        self.length = length;
        self.is_head = method == "HEAD";
        self.expects_continue = false;
        self.fields.clear();

        let mut content_length = None;
        let mut chunked = None;
        let mut close = false;
        let mut persist = false;
        for field in request.headers.iter() {
            let name = field.name.as_bytes();
            let value = field.value;
            if name.eq_ignore_ascii_case(b"content-length") {
                let Some(length) = decimal(value) else {
                    return Progress::Invalid(StatusCode::BAD_REQUEST);
                };
                if content_length.is_some_and(|earlier| earlier != length) {
                    return Progress::Invalid(StatusCode::BAD_REQUEST);
                }
                content_length = Some(length);
            } else if name.eq_ignore_ascii_case(b"transfer-encoding") {
                chunked = Some(
                    tokens(value)
                        .last()
                        .is_some_and(|coding| coding.eq_ignore_ascii_case(b"chunked")),
                );
            } else if name.eq_ignore_ascii_case(b"connection") {
                for token in tokens(value) {
                    close |= token.eq_ignore_ascii_case(b"close");
                    persist |= token.eq_ignore_ascii_case(b"keep-alive");
                }
            } else if name.eq_ignore_ascii_case(b"expect") {
                self.expects_continue = version == 1 && value.eq_ignore_ascii_case(b"100-continue");
            }
            self.fields.push((span(buffer, name), span(buffer, value)));
        }
        // A body with two framings, or one this server cannot delimit, could
        // be read differently by an intermediary. Refuse it.
        self.framing = match (chunked, content_length) {
            (Some(true), None) if version == 1 => Framing::Chunked,
            (Some(_), _) => return Progress::Invalid(StatusCode::BAD_REQUEST),
            (None, Some(length)) => Framing::Length(length),
            (None, None) => Framing::None,
        };
        self.keep_alive = if version == 1 {
            !close
        } else {
            persist && !close
        };
        // Field names are case-insensitive. Luau sees them in lower case.
        for &((start, end), _) in &self.fields {
            buffer[start as usize..end as usize].make_ascii_lowercase();
        }
        Progress::Complete
    }

    pub(super) fn method<'a>(&self, request: &'a [u8]) -> &'a [u8] {
        slice(request, self.method)
    }

    pub(super) fn target<'a>(&'a self, request: &'a [u8]) -> &'a [u8] {
        match &self.uri {
            Some(uri) => uri.as_bytes(),
            None => slice(request, self.target),
        }
    }

    pub(super) fn fields<'a>(
        &'a self,
        request: &'a [u8],
    ) -> impl Iterator<Item = (&'a [u8], &'a [u8])> {
        self.fields
            .iter()
            .map(move |&(name, value)| (slice(request, name), slice(request, value)))
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Chunk {
    #[default]
    Size,
    Data(usize),
    End,
    Trailer,
}

/// The body that follows a parsed head.
#[derive(Default)]
pub(super) struct Body {
    framing: Framing,
    head: usize,
    chunk: Chunk,
    /// Bytes of chunk extensions and of the trailer so far, and the number
    /// of the trailer's fields.
    extensions: usize,
    trailer: usize,
    trailers: usize,
    /// The payload of a chunked body, with its framing removed.
    decoded: Vec<u8>,
}

/// The next line of chunk framing, without its CRLF. A bare line feed or a
/// stray carriage return is refused, as the earlier listener did. So is a
/// line over the limit, whether or not its end has arrived.
fn line(input: &[u8]) -> Result<Option<(&[u8], usize)>, StatusCode> {
    let end = input.iter().position(|&byte| byte == b'\n');
    let line = &input[..end.unwrap_or(input.len())];
    match (end, line.split_last()) {
        (_, Some((_, rest))) if rest.len() > LINE_LIMIT => Err(StatusCode::BAD_REQUEST),
        (Some(end), Some((b'\r', line))) if !line.contains(&b'\r') => Ok(Some((line, end + 1))),
        (Some(_), _) => Err(StatusCode::BAD_REQUEST),
        (None, _) => Ok(None),
    }
}

/// Whether `line` is one valid trailer field.
fn trailer_field(line: &[u8]) -> bool {
    let mut field = [httparse::EMPTY_HEADER];
    let end = [line, b"\r\n\r\n"].concat();
    matches!(
        httparse::parse_headers(&end, &mut field),
        Ok(httparse::Status::Complete((_, [_])))
    )
}

/// The size that a chunk's first line gives, and the length of the extension
/// after it.
fn chunk_size(line: &[u8]) -> Option<(usize, usize)> {
    let digits = line
        .iter()
        .position(|byte| !byte.is_ascii_hexdigit())
        .unwrap_or(line.len());
    let blank = line[digits..]
        .iter()
        .take_while(|&&byte| byte == b' ' || byte == b'\t')
        .count();
    let extension = &line[digits + blank..];
    if digits == 0 || digits > 15 || !(extension.is_empty() || extension[0] == b';') {
        return None;
    }
    let size = usize::from_str_radix(std::str::from_utf8(&line[..digits]).ok()?, 16).ok()?;
    Some((size, extension.len()))
}

impl Body {
    pub(super) fn begin(&mut self, framing: Framing, head: usize) {
        self.framing = framing;
        self.head = head;
        self.chunk = Chunk::Size;
        self.extensions = 0;
        self.trailer = 0;
        self.trailers = 0;
        self.decoded.clear();
    }

    /// Bytes held outside the connection's input buffer.
    pub(super) fn len(&self) -> usize {
        self.decoded.len()
    }

    /// Input bytes the complete request occupies, from its start.
    pub(super) fn consumed(&self) -> usize {
        match self.framing {
            Framing::Length(length) => self.head + length,
            Framing::None | Framing::Chunked => self.head,
        }
    }

    pub(super) fn bytes<'a>(&'a self, request: &'a [u8]) -> &'a [u8] {
        match self.framing {
            Framing::None => &[],
            Framing::Length(length) => &request[self.head..self.head + length],
            Framing::Chunked => &self.decoded,
        }
    }

    pub(super) fn clear(&mut self) {
        self.framing = Framing::None;
        self.decoded = Vec::new();
    }

    /// Take body bytes from `input`, where the request begins at `start`.
    /// Decoded chunk framing is removed from `input` as it is read.
    pub(super) fn decode(&mut self, input: &mut Vec<u8>, start: usize) -> Progress {
        let body = start + self.head;
        match self.framing {
            Framing::None => Progress::Complete,
            Framing::Length(length) => {
                let needed = body + length;
                if input.len() >= needed {
                    Progress::Complete
                } else {
                    input.reserve(needed - input.len());
                    Progress::Partial
                }
            }
            Framing::Chunked => {
                let mut at = body;
                let progress = self.chunks(input, &mut at);
                input.drain(body..at);
                progress
            }
        }
    }

    fn chunks(&mut self, input: &[u8], at: &mut usize) -> Progress {
        loop {
            let rest = &input[*at..];
            match self.chunk {
                Chunk::Size => {
                    let (line, used) = match line(rest) {
                        Ok(Some(found)) => found,
                        Ok(None) => return Progress::Partial,
                        Err(status) => return Progress::Invalid(status),
                    };
                    let Some((size, extension)) = chunk_size(line) else {
                        return Progress::Invalid(StatusCode::BAD_REQUEST);
                    };
                    self.extensions += extension;
                    if self.extensions > EXTENSION_LIMIT {
                        return Progress::Invalid(StatusCode::BAD_REQUEST);
                    }
                    if size > REQUEST_LIMIT - self.decoded.len() {
                        return Progress::Invalid(StatusCode::PAYLOAD_TOO_LARGE);
                    }
                    *at += used;
                    self.chunk = if size == 0 {
                        Chunk::Trailer
                    } else {
                        Chunk::Data(size)
                    };
                }
                Chunk::Data(remaining) => {
                    if rest.is_empty() {
                        return Progress::Partial;
                    }
                    let count = remaining.min(rest.len());
                    self.decoded.extend_from_slice(&rest[..count]);
                    *at += count;
                    self.chunk = if count == remaining {
                        Chunk::End
                    } else {
                        Chunk::Data(remaining - count)
                    };
                }
                Chunk::End => match rest {
                    [b'\r', b'\n', ..] => {
                        *at += 2;
                        self.chunk = Chunk::Size;
                    }
                    [] | [b'\r'] => return Progress::Partial,
                    _ => return Progress::Invalid(StatusCode::BAD_REQUEST),
                },
                Chunk::Trailer => {
                    let (line, used) = match line(rest) {
                        Ok(Some(found)) => found,
                        Ok(None) => return Progress::Partial,
                        Err(status) => return Progress::Invalid(status),
                    };
                    *at += used;
                    if line.is_empty() {
                        return Progress::Complete;
                    }
                    // Trailer fields are checked and dropped.
                    self.trailer += used;
                    self.trailers += 1;
                    if self.trailer > TRAILER_LIMIT
                        || self.trailers > MAX_FIELDS
                        || !trailer_field(line)
                    {
                        return Progress::Invalid(StatusCode::BAD_REQUEST);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> (Head, Progress, Vec<u8>) {
        let mut head = Head::default();
        let mut buffer = text.as_bytes().to_vec();
        let progress = head.parse(&mut buffer, &mut 0);
        (head, progress, buffer)
    }

    fn rejected(text: &str) -> StatusCode {
        match parse(text).1 {
            Progress::Invalid(status) => status,
            _ => panic!("{text:?} was not rejected"),
        }
    }

    #[test]
    fn a_head_reports_its_fields_and_connection_rules() {
        let text = "\r\nPOST /a?b=1 HTTP/1.1\r\nHost: x\r\nX-Mixed: Kept Case \r\nContent-Length: 3\r\n\r\nabc";
        let (head, progress, buffer) = parse(text);
        assert!(matches!(progress, Progress::Complete));
        assert_eq!(head.method(&buffer), b"POST");
        assert_eq!(head.target(&buffer), b"/a?b=1");
        assert_eq!(head.length, text.len() - 3);
        assert_eq!(head.framing, Framing::Length(3));
        assert!(head.keep_alive && !head.is_head && head.version == 1);
        let fields: Vec<_> = head.fields(&buffer).collect();
        assert_eq!(fields[1], (b"x-mixed".as_slice(), b"Kept Case".as_slice()));
        assert_eq!(fields.len(), 3);

        let (head, ..) = parse("HEAD / HTTP/1.1\r\nConnection: Keep-Alive, Close\r\n\r\n");
        assert!(head.is_head && !head.keep_alive && head.framing == Framing::None);
        let (head, ..) = parse("GET / HTTP/1.0\r\n\r\n");
        assert!(!head.keep_alive && head.version == 0);
        let (head, ..) = parse("GET / HTTP/1.0\nconnection: keep-alive\n\n");
        assert!(head.keep_alive);
        let (head, ..) = parse(
            "PUT / HTTP/1.1\r\nTransfer-Encoding: gzip, Chunked\r\nExpect: 100-Continue\r\n\r\n",
        );
        assert!(head.framing == Framing::Chunked && head.expects_continue);
    }

    #[test]
    fn a_head_is_parsed_once_its_blank_line_arrives() {
        let text = b"GET /slow HTTP/1.1\r\nhost: example\r\n\r\n";
        let mut head = Head::default();
        let mut scanned = 0;
        for end in 1..text.len() {
            let mut buffer = text[..end].to_vec();
            assert!(matches!(
                head.parse(&mut buffer, &mut scanned),
                Progress::Partial
            ));
            assert_eq!(scanned, end);
        }
        let mut buffer = text.to_vec();
        assert!(matches!(
            head.parse(&mut buffer, &mut scanned),
            Progress::Complete
        ));
    }

    #[test]
    fn ambiguous_or_malformed_heads_are_rejected() {
        for text in [
            "GET / HTTP/1.1\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\n",
            "GET / HTTP/1.1\r\nContent-Length: +1\r\n\r\n",
            "GET / HTTP/1.1\r\nContent-Length: 1\r\nTransfer-Encoding: chunked\r\n\r\n",
            "GET / HTTP/1.1\r\nTransfer-Encoding: gzip\r\n\r\n",
            "GET / HTTP/1.0\r\nTransfer-Encoding: chunked\r\n\r\n",
            "GET / HTTP/1.1\r\nbad name: x\r\n\r\n",
            "GET /\r\n\r\n",
        ] {
            assert_eq!(rejected(text), StatusCode::BAD_REQUEST, "{text:?}");
        }
        let many = format!(
            "GET / HTTP/1.1\r\n{}\r\n",
            "x: y\r\n".repeat(MAX_FIELDS + 1)
        );
        assert_eq!(rejected(&many), StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE);
    }

    #[test]
    fn a_plain_target_is_one_the_uri_parser_accepts() {
        // The parser judges a path byte by byte, and a query likewise, so a
        // byte it accepts in both places is accepted wherever it stands.
        for byte in 0..=255u8 {
            if !PLAIN_TARGET[byte as usize] {
                continue;
            }
            for target in [vec![b'/', byte], vec![b'/', b'?', byte, b'?']] {
                assert!(
                    hyper::Uri::try_from(target.as_slice()).is_ok(),
                    "{:?} is counted as plain",
                    char::from(byte)
                );
            }
        }
        for target in ["/", "/plaintext", "/a/b.c?d=e&f=%20+g", "/~u/(x)*;:@!$',_-"] {
            assert!(plain_target(target.as_bytes()), "{target}");
        }
        // Everything else is still the parser's to accept or refuse.
        for target in [
            "*",
            "",
            "a",
            "http://example/a",
            "/a#b",
            "/a\"b\"",
            "/a<b",
            "/\u{e9}",
        ] {
            assert!(!plain_target(target.as_bytes()), "{target}");
        }
        for target in [
            "*",
            "http://example/a",
            "/a#b",
            "/a\"b\"",
            "/%C3%A9",
            "/\u{e9}",
        ] {
            let (head, progress, buffer) = parse(&format!("GET {target} HTTP/1.1\r\n\r\n"));
            assert!(matches!(progress, Progress::Complete), "{target}");
            let kept = target.split('#').next().unwrap();
            assert_eq!(head.target(&buffer), kept.as_bytes());
        }
        // A target without a path gets one, and a plain one that follows on
        // the same connection is not taken for it.
        let mut head = Head::default();
        for (target, seen) in [
            ("http://example", "http://example/"),
            ("/a?b#c?d", "/a?b"),
            ("/plain", "/plain"),
        ] {
            let mut buffer = format!("GET {target} HTTP/1.1\r\n\r\n").into_bytes();
            assert!(matches!(
                head.parse(&mut buffer, &mut 0),
                Progress::Complete
            ));
            assert_eq!(head.target(&buffer), seen.as_bytes());
        }
        assert_eq!(
            rejected("GET /a<b HTTP/1.1\r\n\r\n"),
            StatusCode::BAD_REQUEST
        );
    }

    fn decode(parts: &[&[u8]]) -> (Result<bool, StatusCode>, Vec<u8>, Vec<u8>) {
        let mut body = Body::default();
        let mut input = b"HEAD".to_vec();
        body.begin(Framing::Chunked, 4);
        let mut complete = false;
        for part in parts {
            input.extend_from_slice(part);
            match body.decode(&mut input, 0) {
                Progress::Partial => {}
                Progress::Complete => complete = true,
                Progress::Invalid(status) => return (Err(status), Vec::new(), input),
            }
        }
        (Ok(complete), body.bytes(&input).to_vec(), input)
    }

    #[test]
    fn chunked_bodies_decode_across_arbitrary_reads() {
        // A line of chunk framing ends with CRLF and holds no other CR.
        for wire in [
            b"3\nabc\r\n0\r\n\r\n".as_slice(),
            b"3\r\nabc\n0\r\n\r\n",
            b"3\r\r\nabc\r\n0\r\n\r\n",
            b"3\r\nabc\r\n0\r\nx: 1\n\r\n",
        ] {
            assert_eq!(decode(&[wire]).0, Err(StatusCode::BAD_REQUEST));
        }

        let wire = b"5\r\nhello\r\n1 ;note=1\r\n \r\n6\r\nworld!\r\n0\r\nx-trailer: 1\r\n\r\nNEXT";
        let (complete, body, input) = decode(&[wire]);
        assert_eq!(complete, Ok(true));
        assert_eq!(body, b"hello world!");
        assert_eq!(
            input, b"HEADNEXT",
            "framing is consumed and later input kept"
        );

        let bytes: Vec<&[u8]> = wire.chunks(1).collect();
        let (complete, body, input) = decode(&bytes);
        assert_eq!(
            (complete, body.as_slice()),
            (Ok(true), b"hello world!".as_slice())
        );
        assert_eq!(input, b"HEADNEXT");

        assert_eq!(decode(&[b"5\r\nhel"]).0, Ok(false));
        assert_eq!(decode(&[b"zz\r\n"]).0, Err(StatusCode::BAD_REQUEST));
        assert_eq!(decode(&[b"1\r\nab\r\n"]).0, Err(StatusCode::BAD_REQUEST));
        assert_eq!(decode(&[b"5 x\r\n"]).0, Err(StatusCode::BAD_REQUEST));
        assert_eq!(
            decode(&[b"100001\r\n"]).0,
            Err(StatusCode::PAYLOAD_TOO_LARGE)
        );
    }

    #[test]
    fn chunk_framing_has_the_same_limits_however_it_arrives() {
        let refused = Err(StatusCode::BAD_REQUEST);
        let extended = |length: usize, chunks: usize| {
            let extension = "e".repeat(length - 1);
            format!("1;{extension}\r\nx\r\n").repeat(chunks) + "0\r\n\r\n"
        };
        let trailed = |trailer: &str| format!("1\r\nx\r\n0\r\n{trailer}\r\n");
        let cases = [
            (extended(9_000, 1), Ok(true)),
            (extended(EXTENSION_LIMIT - 1, 1), Ok(true)),
            (extended(EXTENSION_LIMIT + 1, 1), refused),
            // All the extensions of a body count together.
            (extended(9_000, 2), refused),
            (format!("1{}\r\nx\r\n", " ".repeat(LINE_LIMIT)), refused),
            (trailed("x-sum: a\tb \u{e9}\r\nx-empty:\r\n"), Ok(true)),
            (trailed(&"x: y\r\n".repeat(MAX_FIELDS)), Ok(true)),
            (trailed(&"x: y\r\n".repeat(MAX_FIELDS + 1)), refused),
            (trailed(&format!("x: {}\r\n", "y".repeat(9_000))), Ok(true)),
            (
                trailed(&format!("x: {}\r\n", "y".repeat(9_000)).repeat(2)),
                refused,
            ),
            // A trailer is made of fields.
            (trailed("no colon\r\n"), refused),
            (trailed(": no name\r\n"), refused),
            (trailed("bad name: x\r\n"), refused),
            (trailed("name : x\r\n"), refused),
            (trailed("x: y\r\n folded\r\n"), refused),
            (trailed("x: a\0b\r\n"), refused),
            (trailed("x: a\x1bb\r\n"), refused),
            (trailed("x: a\x7fb\r\n"), refused),
        ];
        for (wire, expected) in cases {
            let shown = &wire[..wire.len().min(60)];
            let wire = wire.as_bytes();
            assert_eq!(decode(&[wire]).0, expected, "{shown:?} at once");
            for size in [7, 1_000, 4_096] {
                let parts: Vec<&[u8]> = wire.chunks(size).collect();
                assert_eq!(decode(&parts).0, expected, "{shown:?} in {size}s");
            }
        }
    }

    #[test]
    fn sized_bodies_wait_for_every_byte() {
        let mut body = Body::default();
        let mut input = b"xxHEADab".to_vec();
        body.begin(Framing::Length(3), 4);
        assert!(matches!(body.decode(&mut input, 2), Progress::Partial));
        input.extend_from_slice(b"cNEXT");
        assert!(matches!(body.decode(&mut input, 2), Progress::Complete));
        assert_eq!(body.bytes(&input[2..]), b"abc");
        assert_eq!((body.consumed(), body.len()), (7, 0));
    }
}
