//! One HTTP request per connection. Closing directly after a response keeps
//! rejected requests from tying up the serial worker draining unread bodies.
use super::{ADDRESS, LIMIT, Renderer, Request, error, rpc, supported};
use http::StatusCode as Status;
use serde_json::Value;
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    net::{Shutdown, TcpStream},
    time::{Duration, Instant},
};

pub(super) const IO_TIMEOUT: Duration = Duration::from_secs(3);
const HEADER_LIMIT: usize = 16 * 1024;

// Socket timeouts alone reset on every read/write. Recompute the time left
// in the whole upload or download, even if the peer keeps making progress.
struct Deadline<'a>(&'a TcpStream, Instant);

impl Deadline<'_> {
    fn remaining(&self) -> io::Result<Duration> {
        self.1
            .checked_duration_since(Instant::now())
            .filter(|t| !t.is_zero())
            .ok_or(io::ErrorKind::TimedOut.into())
    }
}

impl Read for Deadline<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.set_read_timeout(Some(self.remaining()?))?;
        self.0.read(buf)
    }
}

impl Write for Deadline<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.set_write_timeout(Some(self.remaining()?))?;
        self.0.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

pub(super) fn serve(
    socket: TcpStream,
    auth: Option<&str>,
    timeout: Duration,
    send: &impl Fn(Request),
    renderer: &Renderer,
) -> io::Result<()> {
    let mut input = BufReader::new(Deadline(&socket, Instant::now() + timeout));
    let bytes = match request(&mut input, auth) {
        Ok(bytes) => bytes,
        Err(status) => return respond(&socket, timeout, status, ""),
    };
    let result = match serde_json::from_slice(&bytes) {
        Ok(value) => rpc(value, send, renderer),
        Err(_) => Some(error(Value::Null, -32700, "Parse error")),
    };
    match result {
        Some(data) => respond(&socket, timeout, Status::OK, &data.to_string()),
        None => respond(&socket, timeout, Status::ACCEPTED, ""),
    }
}

fn respond(socket: &TcpStream, timeout: Duration, status: Status, body: &str) -> io::Result<()> {
    // Tool execution and rendering don't count against network deadlines.
    let mut output = Deadline(socket, Instant::now() + timeout);
    let headers = format!(
        "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    output.write_all(headers.as_bytes())?;
    output.write_all(body.as_bytes())?;
    // Signal the end of the response before dropping a socket with unread data.
    socket.shutdown(Shutdown::Write)
}

fn read_error(err: io::Error) -> Status {
    if matches!(
        err.kind(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
    ) {
        Status::REQUEST_TIMEOUT
    } else {
        Status::BAD_REQUEST
    }
}

fn request(input: &mut BufReader<Deadline<'_>>, auth: Option<&str>) -> Result<Vec<u8>, Status> {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        let left = HEADER_LIMIT - head.len();
        if left == 0 {
            return Err(Status::REQUEST_HEADER_FIELDS_TOO_LARGE);
        }
        let n = input
            .by_ref()
            .take(left as u64)
            .read_until(b'\n', &mut head)
            .map_err(read_error)?;
        if n == 0 {
            return Err(Status::BAD_REQUEST);
        }
    }

    let mut headers = [httparse::EMPTY_HEADER; 64];
    let mut req = httparse::Request::new(&mut headers);
    match req.parse(&head) {
        Ok(httparse::Status::Complete(n)) if n == head.len() => {}
        Err(httparse::Error::TooManyHeaders) => {
            return Err(Status::REQUEST_HEADER_FIELDS_TOO_LARGE);
        }
        _ => return Err(Status::BAD_REQUEST),
    }
    let header = |name: &str| {
        let mut values = req
            .headers
            .iter()
            .filter(|h| h.name.eq_ignore_ascii_case(name));
        let value = values
            .next()
            .map(|h| std::str::from_utf8(h.value))
            .transpose()
            .map_err(|_| Status::BAD_REQUEST)?;
        if values.next().is_some() {
            return Err(Status::BAD_REQUEST);
        }
        Ok(value)
    };
    // Codex is a native client. Reject browser requests and DNS rebinding.
    if header("Host")? != Some(ADDRESS) || header("Origin")?.is_some() {
        return Err(Status::FORBIDDEN);
    }
    if auth.is_some() && header("Authorization")? != auth {
        return Err(Status::UNAUTHORIZED);
    }
    if req.path != Some("/mcp") {
        return Err(Status::NOT_FOUND);
    }
    if req.method != Some("POST") {
        return Err(Status::METHOD_NOT_ALLOWED);
    }
    if !header("Content-Type")?.is_some_and(|s| {
        s.split(';')
            .next()
            .is_some_and(|mime| mime.trim().eq_ignore_ascii_case("application/json"))
    }) {
        return Err(Status::UNSUPPORTED_MEDIA_TYPE);
    }
    if header("MCP-Protocol-Version")?.is_some_and(|s| !supported(s)) {
        return Err(Status::BAD_REQUEST);
    }

    let size = match (header("Content-Length")?, header("Transfer-Encoding")?) {
        (None, Some(v)) if v.eq_ignore_ascii_case("chunked") => None,
        (Some(v), None) if !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()) => {
            let n = v.parse::<usize>().map_err(|_| Status::PAYLOAD_TOO_LARGE)?;
            if n > LIMIT {
                return Err(Status::PAYLOAD_TOO_LARGE);
            }
            Some(n)
        }
        (None, None) => Some(0),
        _ => return Err(Status::BAD_REQUEST),
    };
    if let Some(expect) = header("Expect")? {
        if !expect.eq_ignore_ascii_case("100-continue") {
            return Err(Status::EXPECTATION_FAILED);
        }
        input
            .get_mut()
            .write_all(b"HTTP/1.1 100 Continue\r\n\r\n")
            .map_err(read_error)?;
    }
    if let Some(n) = size {
        let mut body = vec![0; n];
        input.read_exact(&mut body).map_err(read_error)?;
        Ok(body)
    } else {
        chunked(input)
    }
}

fn chunked(input: &mut impl BufRead) -> Result<Vec<u8>, Status> {
    let mut body = Vec::new();
    let mut line = Vec::new();
    loop {
        line.clear();
        input
            .by_ref()
            .take(1024)
            .read_until(b'\n', &mut line)
            .map_err(read_error)?;
        let n = match httparse::parse_chunk_size(&line) {
            Ok(httparse::Status::Complete((_, n)))
                if line.first().is_some_and(u8::is_ascii_hexdigit) =>
            {
                n
            }
            _ => return Err(Status::BAD_REQUEST),
        };
        let start = body.len();
        if n > (LIMIT - start) as u64 {
            return Err(Status::PAYLOAD_TOO_LARGE);
        }
        body.resize(start + n as usize, 0);
        input.read_exact(&mut body[start..]).map_err(read_error)?;
        let mut end = [0; 2];
        input.read_exact(&mut end).map_err(read_error)?;
        if end != *b"\r\n" {
            return Err(Status::BAD_REQUEST);
        }
        if n == 0 {
            return Ok(body);
        }
    }
}

#[test]
fn abandoned_download_times_out() -> io::Result<()> {
    use std::net::TcpListener;
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let _client = TcpStream::connect(listener.local_addr()?)?;
    let (socket, _) = listener.accept()?;
    let body = "x".repeat(16 * 1024 * 1024);
    let result = respond(&socket, Duration::from_millis(100), Status::OK, &body);
    assert!(
        matches!(result, Err(e) if matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock))
    );
    Ok(())
}

#[test]
fn ready_socket_cannot_extend_expired_deadline() -> io::Result<()> {
    use std::net::TcpListener;
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let mut client = TcpStream::connect(listener.local_addr()?)?;
    let (socket, _) = listener.accept()?;
    client.write_all(b"next")?;
    let mut expired = Deadline(&socket, Instant::now());
    assert!(matches!(expired.read(&mut [0]), Err(e) if e.kind() == io::ErrorKind::TimedOut));
    assert!(matches!(expired.write(b"next"), Err(e) if e.kind() == io::ErrorKind::TimedOut));
    Ok(())
}
