//! Stateless Streamable HTTP. Only the UI thread touches the live library.
//! A single background worker bounds concurrent rendering, dispatches requests
//! in order and never holds a library lock while waiting for the UI.
mod annotate;
mod tools;

use hoop_core::library::{Change, Destination, Details, Library, Revision};
use hoop_runtime::Renderer;
use serde_json::{Value, json};
use std::{
    io::{self, Read},
    sync::mpsc::{Sender, channel},
    time::{Duration, Instant},
};
use tiny_http::{Header, Method, Response, Server};

const LIMIT: usize = 2 * 1024 * 1024;
const WAIT: Duration = Duration::from_secs(10);
const ADDRESS: &str = "127.0.0.1:39741";
const VERSION: &str = "2025-11-25";

pub struct Request {
    params: Value,
    validate: bool,
    response: Sender<Result<Output, String>>,
    expires: Instant,
}
struct Output {
    data: Value,
    staged: Vec<Revision>,
    image: Option<annotate::FrameImage>,
    focus: Option<Destination>,
}
impl From<Value> for Output {
    fn from(data: Value) -> Self {
        Self {
            data,
            staged: Vec::new(),
            image: None,
            focus: None,
        }
    }
}
/// Complete a tool response after the desktop has applied any requested navigation.
#[must_use]
pub struct PendingReply {
    response: Sender<Result<Output, String>>,
    result: Result<Output, String>,
}

impl PendingReply {
    pub fn finish(self, navigate: impl FnOnce(Destination) -> Result<(), &'static str>) {
        let result = self.result.and_then(|out| {
            if let Some(destination) = out.focus {
                navigate(destination)?;
            }
            Ok(out)
        });
        let _ = self.response.send(result);
    }
}

impl Request {
    /// Allow recovery of the live snapshot after a failed save. No mutation
    /// or camera/navigation command is available through this shared borrow.
    pub fn recover(self, library: &Library) -> PendingReply {
        let result = if Instant::now() >= self.expires {
            Err("Hoop did not respond".into())
        } else {
            tools::recover(&self.params, library)
        };
        PendingReply {
            response: self.response,
            result,
        }
    }

    /// Apply exactly once from a Rune update, passing the desktop's save sink.
    pub fn apply(
        self,
        library: &mut Library,
        save: impl FnMut(Change),
        details: impl FnOnce(String) -> Details,
    ) -> PendingReply {
        let result = if Instant::now() >= self.expires {
            Err("Hoop did not respond".into())
        } else if self.validate {
            tools::stage(&self.params["arguments"], library).map(|staged| Output {
                staged,
                ..Value::Null.into()
            })
        } else {
            tools::run(self.params, library, save, details)
        };
        PendingReply {
            response: self.response,
            result,
        }
    }
}

pub fn start(send: impl Fn(Request) + Send + Sync + 'static) -> io::Result<()> {
    let server = Server::http(ADDRESS).map_err(io::Error::other)?;
    let auth = match std::env::var("HOOP_MCP_TOKEN") {
        Ok(v) if !v.trim().is_empty() => Some(format!("Bearer {v}")),
        Err(std::env::VarError::NotPresent) => None,
        _ => return Err(io::Error::other("Invalid HOOP_MCP_TOKEN")),
    };
    std::thread::Builder::new()
        .name("Hoop MCP".into())
        .spawn(move || {
            let renderer = Renderer::default();
            for req in server.incoming_requests() {
                if let Err(e) = http(req, auth.as_deref(), &send, &renderer) {
                    eprintln!("Hoop MCP: {e}");
                }
            }
        })?;
    Ok(())
}

fn http(
    mut req: tiny_http::Request,
    auth: Option<&str>,
    send: &impl Fn(Request),
    renderer: &Renderer,
) -> io::Result<()> {
    let header = |name| {
        req.headers()
            .iter()
            .find(|h| h.field.equiv(name))
            .map(|h| h.value.as_str())
    };
    // Codex is a native client. Reject browser requests and DNS rebinding.
    let reject = if header("Host") != Some(ADDRESS) || header("Origin").is_some() {
        403
    } else if auth.is_some() && header("Authorization") != auth {
        401
    } else if req.url() != "/mcp" {
        404
    } else if req.method() != &Method::Post {
        405
    } else if !header("Content-Type").is_some_and(|s| {
        s.split(';')
            .next()
            .is_some_and(|mime| mime.trim().eq_ignore_ascii_case("application/json"))
    }) {
        415
    } else if header("MCP-Protocol-Version").is_some_and(|s| !supported(s)) {
        400
    } else if req.body_length().is_some_and(|len| len > LIMIT) {
        413
    } else {
        0
    };
    if reject != 0 {
        return req.respond(Response::empty(reject));
    }
    let mut body = Vec::new();
    req.as_reader()
        .take(LIMIT as u64 + 1)
        .read_to_end(&mut body)?;
    if body.len() > LIMIT {
        return req.respond(Response::empty(413));
    }
    let result = match serde_json::from_slice(&body) {
        Ok(value) => rpc(value, send, renderer),
        Err(_) => Some(error(Value::Null, -32700, "Parse error")),
    };
    match result {
        None => req.respond(Response::empty(202)),
        Some(value) => req.respond(
            Response::from_string(value.to_string()).with_header(
                Header::from_bytes("Content-Type", "application/json")
                    .map_err(|_| io::Error::other("invalid header"))?,
            ),
        ),
    }
}

fn supported(version: &str) -> bool {
    matches!(version, "2025-03-26" | "2025-06-18" | VERSION)
}

fn error(id: Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

fn rpc(mut value: Value, send: &impl Fn(Request), renderer: &Renderer) -> Option<Value> {
    if value["jsonrpc"] != "2.0" || !value["method"].is_string() {
        return Some(error(Value::Null, -32600, "Invalid request"));
    }
    let id = value.get("id")?.clone();
    let mut params = value["params"].take();
    let result = match value["method"].as_str()? {
        "initialize" => {
            let version = params["protocolVersion"]
                .as_str()
                .filter(|v| supported(v))
                .unwrap_or(VERSION);
            json!({"protocolVersion":version,"capabilities":{"tools":{}},"serverInfo":{"name":"hoop","version":env!("CARGO_PKG_VERSION")}})
        }
        "ping" => json!({}),
        "tools/list" => json!({"tools":tools::list()}),
        "tools/call" => {
            if !params["name"].is_string() {
                return Some(error(id, -32602, "Missing tool name"));
            }
            if params.get("arguments").is_none() {
                params["arguments"] = json!({});
            }
            match call(params, send, renderer) {
                Ok(content) => content,
                Err(e) => json!({"isError":true,"content":[{"type":"text","text":e}]}),
            }
        }
        _ => return Some(error(id, -32601, "Method not found")),
    };
    Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
}

fn dispatch(params: Value, validate: bool, send: &impl Fn(Request)) -> Result<Output, String> {
    let (response, rx) = channel();
    send(Request {
        params,
        validate,
        response,
        expires: Instant::now() + WAIT,
    });
    rx.recv_timeout(WAIT).map_err(|_| "Hoop did not respond")?
}

fn call(params: Value, send: &impl Fn(Request), renderer: &Renderer) -> Result<Value, String> {
    tools::check_arguments(&params)?;
    if params["name"] == "commit_frames" {
        // Only this serial worker can change a design's source or dimensions.
        // Re-stage at commit so concurrent UI moves and stars are preserved.
        let staged = dispatch(params.clone(), true, send)?.staged;
        for revision in staged {
            let (_, w, h) = revision.frame.bounds.geometry();
            renderer.render(&revision.meta.content, w.round() as u32, h.round() as u32)?;
        }
    }
    let Output { data, image, .. } = dispatch(params, false, send)?;
    let mut content = vec![json!({"type":"text","text":data.to_string()})];
    if let Some(image) = image {
        content.push(json!({"type":"image","mimeType":"image/png","data":image.draw(renderer)?}));
    }
    Ok(json!({"content":content,"structuredContent":data}))
}

#[cfg(test)]
mod tests;
