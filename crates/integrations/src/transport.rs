use crate::Error;
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
    thread,
    time::{Duration, Instant},
};
use tungstenite::{Message, client::client_with_config, protocol::WebSocketConfig};

const MAX: usize = 8 * 1024 * 1024;
const WAIT: Duration = Duration::from_secs(8);

// One request at a time. A blocked child cannot stall the caller indefinitely,
// even when its input pipe is full. Neither stderr nor account data is logged.
pub(crate) struct Session {
    child: Child,
    out: SyncSender<Value>,
    replies: Receiver<Value>,
    next: u64,
}

impl Drop for Session {
    fn drop(&mut self) {
        // Own only the proxy process or our private stdio child. Never stop
        // the user's daemon or interrupt a turn via app-server RPC.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Session {
    pub fn connect(mut cmd: Command, proxy: bool) -> Result<Self, Error> {
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| Error::Offline)?;
        let (out, requests) = mpsc::sync_channel(8);
        let (inbound, replies) = mpsc::sync_channel(8);
        let stdin = child.stdin.take().ok_or(Error::Offline)?;
        let stdout = child.stdout.take().ok_or(Error::Offline)?;
        let response = out.clone();
        let mut session = Self {
            child,
            out,
            replies,
            next: 0,
        };
        thread::Builder::new()
            .name("Hoop Codex transport".into())
            .spawn(move || {
                if proxy {
                    websocket(stdin, stdout, requests, inbound)
                } else {
                    stdio(stdin, stdout, requests, inbound, response)
                }
            })
            .map_err(|_| Error::Offline)?;
        let init = session.call(
            "initialize",
            json!({
                "clientInfo":{"name":"hoop","title":"Hoop","version":env!("CARGO_PKG_VERSION")},
                "capabilities":{"experimentalApi":true}
            }),
        )?;
        if !init["userAgent"].is_string() {
            return Err(Error::Unsupported);
        }
        session.write(json!({"method":"initialized"}))?;
        Ok(session)
    }

    fn write(&self, v: Value) -> Result<(), Error> {
        self.out.try_send(v).map_err(|_| Error::Offline)
    }
    pub fn call(&mut self, method: &'static str, params: Value) -> Result<Value, Error> {
        self.next += 1;
        self.write(json!({"id":self.next,"method":method,"params":params}))?;
        let deadline = Instant::now() + WAIT;
        loop {
            let wait = deadline
                .checked_duration_since(Instant::now())
                .ok_or(Error::Timeout)?;
            let mut response = self.replies.recv_timeout(wait).map_err(|e| match e {
                RecvTimeoutError::Disconnected => Error::Offline,
                RecvTimeoutError::Timeout => Error::Timeout,
            })?;
            if response["id"] != self.next {
                continue;
            }
            if let Some(err) = response.get("error") {
                let msg = err["message"]
                    .as_str()
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                return Err(
                    if method == "thread/resume"
                        && err["code"] == -32600
                        && params["threadId"].as_str().is_some_and(|id| {
                            err["message"] == format!("thread {id} already has an active writer")
                        })
                    {
                        Error::ActiveWriter
                    } else if err["code"] == -32601 {
                        Error::Unsupported
                    } else if msg.contains("busy")
                        || msg.contains("already active")
                        || msg.contains("in progress")
                    {
                        Error::Busy
                    } else if msg.contains("not found")
                        || msg.contains("no rollout")
                        || msg.contains("unknown thread")
                    {
                        Error::Missing
                    } else {
                        Error::Rejected
                    },
                );
            }
            return response
                .get_mut("result")
                .map(Value::take)
                .ok_or(Error::Unsupported);
        }
    }
}

// Server requests also carry IDs. Never mistake them for an acknowledgement,
// execute tools, supply credentials, or grant permissions.
fn receive(bytes: &[u8], inbound: &SyncSender<Value>) -> Result<Option<Value>, ()> {
    let msg: Value = serde_json::from_slice(bytes).map_err(|_| ())?;
    if msg.get("id").is_none() {
        return Ok(None);
    }
    if msg.get("method").is_some() {
        return Ok(Some(
            json!({"id":msg["id"],"error":{"code":-32601,"message":"Unsupported by Hoop"}}),
        ));
    }
    inbound.try_send(msg).map_err(|_| ())?;
    Ok(None)
}

fn stdio(
    mut stdin: ChildStdin,
    stdout: ChildStdout,
    requests: Receiver<Value>,
    inbound: SyncSender<Value>,
    response: SyncSender<Value>,
) {
    if thread::Builder::new()
        .name("Hoop Codex writer".into())
        .spawn(move || {
            for msg in requests {
                if writeln!(stdin, "{msg}")
                    .and_then(|_| stdin.flush())
                    .is_err()
                {
                    break;
                }
            }
        })
        .is_err()
    {
        return;
    }
    let mut input = BufReader::new(stdout);
    let mut line = Vec::new();
    loop {
        line.clear();
        let Ok(1..) = input
            .by_ref()
            .take(MAX as u64 + 1)
            .read_until(b'\n', &mut line)
        else {
            break;
        };
        if line.len() > MAX {
            break;
        }
        match receive(&line, &inbound) {
            Ok(None) => {}
            Ok(Some(reply)) => {
                if response.try_send(reply).is_err() {
                    break;
                }
            }
            Err(()) => break,
        }
    }
}

// `codex app-server proxy` forwards socket bytes unchanged. The daemon expects
// a WebSocket handshake followed by masked text frames, unlike --stdio.
enum Event {
    Bytes(Vec<u8>),
    Write(Value),
    Eof,
}
struct Pipe {
    output: ChildStdin,
    events: Receiver<Event>,
    buffered: io::Cursor<Vec<u8>>,
    pending: Option<Value>,
}
impl Write for Pipe {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.output.write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.output.flush()
    }
}
impl Read for Pipe {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.buffered.read(buf)?;
        if n > 0 {
            return Ok(n);
        }
        match self.events.recv() {
            Ok(Event::Bytes(v)) => {
                self.buffered = io::Cursor::new(v);
                self.buffered.read(buf)
            }
            Ok(Event::Write(v)) => {
                self.pending = Some(v);
                Err(io::ErrorKind::WouldBlock.into())
            }
            Ok(Event::Eof) | Err(_) => Ok(0),
        }
    }
}
fn websocket(
    stdin: ChildStdin,
    mut stdout: ChildStdout,
    requests: Receiver<Value>,
    inbound: SyncSender<Value>,
) {
    let (tx, events) = mpsc::sync_channel(8);
    let data = tx.clone();
    if thread::Builder::new()
        .name("Hoop Codex proxy".into())
        .spawn(move || {
            let mut buf = [0; 8192];
            while let Ok(n @ 1..) = stdout.read(&mut buf) {
                if data.send(Event::Bytes(buf[..n].to_vec())).is_err() {
                    return;
                }
            }
            let _ = data.send(Event::Eof);
        })
        .is_err()
    {
        return;
    }
    let stream = Pipe {
        output: stdin,
        events,
        buffered: io::Cursor::default(),
        pending: None,
    };
    let config = WebSocketConfig::default()
        .max_message_size(Some(MAX))
        .max_frame_size(Some(MAX));
    let Ok((mut ws, _)) = client_with_config("ws://localhost/", stream, Some(config)) else {
        return;
    };
    if thread::Builder::new()
        .name("Hoop Codex output".into())
        .spawn(move || {
            for request in requests {
                if tx.send(Event::Write(request)).is_err() {
                    break;
                }
            }
        })
        .is_err()
    {
        return;
    }
    loop {
        let reply = match ws.read() {
            Ok(Message::Text(msg)) => match receive(msg.as_bytes(), &inbound) {
                Ok(r) => r,
                Err(()) => break,
            },
            Ok(Message::Ping(_) | Message::Pong(_)) => None,
            Ok(Message::Close(_) | Message::Frame(_) | Message::Binary(_)) => break,
            Err(tungstenite::Error::Io(e)) if e.kind() == io::ErrorKind::WouldBlock => {
                ws.get_mut().pending.take()
            }
            Err(_) => break,
        };
        if let Some(msg) = reply
            && ws.send(Message::text(msg.to_string())).is_err()
        {
            break;
        }
    }
}
