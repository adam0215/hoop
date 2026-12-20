//! Stateless Streamable HTTP. Only the UI thread touches the live library.
//! A single background worker bounds concurrent rendering, dispatches requests
//! in order and never holds a library lock while waiting for the UI.
mod annotate;
mod tools;
mod transport;
mod workspace;

use hoop_core::library::{Change, Destination, Details, Library};
use hoop_runtime::Renderer;
use serde_json::{Value, json};
use std::{
    io,
    net::TcpListener,
    sync::mpsc::{Sender, channel},
    time::{Duration, Instant},
};

const LIMIT: usize = 2 * 1024 * 1024;
const WAIT: Duration = Duration::from_secs(10);
const ADDRESS: &str = "127.0.0.1:39741";
const VERSION: &str = "2025-11-25";

pub struct Request {
    params: Value,
    phase: workspace::Phase,
    response: Sender<Result<Output, String>>,
    expires: Instant,
}
struct Output {
    data: Value,
    draft: Option<Box<Library>>,
    image: Option<annotate::FrameImage>,
    focus: Option<Destination>,
}
impl From<Value> for Output {
    fn from(data: Value) -> Self {
        Self {
            data,
            draft: None,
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
            tools::recover(&self.params, &self.phase, library)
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
        } else {
            match self.phase {
                workspace::Phase::Read => workspace::snapshot(&self.params["arguments"], library),
                workspace::Phase::Publish(batch) => batch.publish(library, save),
                workspace::Phase::Normal => tools::run(self.params, library, save, details),
            }
        };
        PendingReply {
            response: self.response,
            result,
        }
    }
}

pub fn start(send: impl Fn(Request) + Send + Sync + 'static) -> io::Result<()> {
    let server = TcpListener::bind(ADDRESS)?;
    let auth = match std::env::var("HOOP_MCP_TOKEN") {
        Ok(v) if !v.trim().is_empty() => Some(format!("Bearer {v}")),
        Err(std::env::VarError::NotPresent) => None,
        _ => return Err(io::Error::other("Invalid HOOP_MCP_TOKEN")),
    };
    std::thread::Builder::new()
        .name("Hoop MCP".into())
        .spawn(move || {
            let renderer = Renderer::default();
            for socket in server.incoming() {
                let result = socket.and_then(|socket| {
                    transport::serve(
                        socket,
                        auth.as_deref(),
                        transport::IO_TIMEOUT,
                        &send,
                        &renderer,
                    )
                });
                if let Err(e) = result {
                    eprintln!("Hoop MCP: {e}");
                }
            }
        })?;
    Ok(())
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

fn dispatch(
    params: Value,
    phase: workspace::Phase,
    send: &impl Fn(Request),
) -> Result<Output, String> {
    let (response, rx) = channel();
    send(Request {
        params,
        phase,
        response,
        expires: Instant::now() + WAIT,
    });
    rx.recv_timeout(WAIT).map_err(|_| "Hoop did not respond")?
}

fn call(params: Value, send: &impl Fn(Request), renderer: &Renderer) -> Result<Value, String> {
    tools::check_arguments(&params)?;
    let mut images = Vec::new();
    let Output { data, image, .. } = if workspace::handles(&params) {
        let snapshot = dispatch(params.clone(), workspace::Phase::Read, send)?;
        let draft = snapshot.draft.ok_or("Project unavailable")?;
        let tool = params["name"].as_str().ok_or("Missing tool name")?;
        if workspace::discovery(tool) {
            // Discovery has no publish channel. Keep recovery status through
            // the off-thread graph lookup, including cached responses.
            let mut data =
                workspace::discover(tool, &params["arguments"], &draft.projects[0], renderer)?;
            if snapshot.data["saving_failed"] == true {
                data["saving_failed"] = true.into();
            }
            data.into()
        } else {
            workspace::process(params, *draft, renderer, send, &mut images)?
        }
    } else {
        dispatch(params, workspace::Phase::Normal, send)?
    };
    let mut content = vec![json!({"type":"text","text":data.to_string()})];
    content.extend(images);
    if let Some(image) = image {
        content.push(json!({"type":"image","mimeType":"image/png","data":image.draw(renderer)?}));
    }
    Ok(json!({"content":content,"structuredContent":data}))
}

#[cfg(test)]
mod tests;
