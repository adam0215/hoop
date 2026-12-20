//! Lazy browser workers for MCP, live playback and desktop previews. Only call from background threads.
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    io::{self, BufRead, BufReader, BufWriter, Cursor, Read, Write},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex, OnceLock,
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Debug)]
pub struct Preview {
    pub png: Vec<u8>,
    pub rgba: Vec<u8>,
}
type Output = Result<Arc<Preview>, String>;

// Allow cold startup in addition to the worker's 12 s JavaScript timer.
// That timer cannot run during synchronous type checking or blocked pipe I/O.
const WORKER_TIMEOUT: Duration = Duration::from_secs(15);
// A maximum-size 16-megapixel RGBA preview takes about 86 MiB in base64.
const MAX_REPLY: u64 = 128 << 20;

struct Worker {
    child: Child,
    input: Option<SyncSender<Value>>,
    replies: Receiver<io::Result<Value>>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        // EOF lets Playwright close Chromium and remove its temporary profile.
        // Never join the I/O thread. A broken worker can have a blocked pipe.
        drop(self.input.take());
        let deadline = Instant::now() + Duration::from_secs(1);
        while Instant::now() < deadline {
            match self.child.try_wait() {
                Ok(Some(_)) => return,
                Ok(None) => thread::sleep(Duration::from_millis(10)),
                Err(_) => break,
            }
        }
        if self.child.kill().is_ok() {
            let _ = self.child.wait();
        } else {
            let _ = self.child.try_wait();
        }
    }
}

impl Worker {
    fn new() -> Result<Self, String> {
        let dir = std::env::var_os("HOOP_WEB_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web"));
        Self::spawn(
            Command::new(std::env::var_os("HOOP_NODE").unwrap_or_else(|| "node".into()))
                .current_dir(dir)
                .arg("--max-old-space-size=512")
                .arg("worker.mjs"),
        )
    }

    fn spawn(command: &mut Command) -> Result<Self, String> {
        let (input, requests) = mpsc::sync_channel::<Value>(1);
        let (output, replies) = mpsc::sync_channel(1);
        let child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Cannot start Hoop web worker: {e}"))?;
        // Own the process before any fallible setup so failures also reap it.
        let mut worker = Self {
            child,
            input: Some(input),
            replies,
        };
        let mut stdin = BufWriter::new(worker.child.stdin.take().ok_or("Missing worker input")?);
        let mut reader = BufReader::new(worker.child.stdout.take().ok_or("Missing worker output")?);
        thread::Builder::new()
            .name("Hoop web worker I/O".into())
            .spawn(move || {
                for request in requests {
                    let reply = exchange(&mut stdin, &mut reader, &request);
                    if output.send(reply).is_err() {
                        break;
                    }
                }
            })
            .map_err(|e| format!("Cannot start web worker I/O: {e}"))?;
        Ok(worker)
    }

    fn send(&mut self, request: &Value, deadline: Instant) -> Result<Value, String> {
        let request = request.clone();
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .ok_or("Web worker timed out")?;
        self.input
            .as_ref()
            .ok_or("Worker closed")?
            .try_send(request)
            .map_err(|_| "Web worker stopped")?;
        self.replies
            .recv_timeout(remaining)
            .map_err(|e| match e {
                RecvTimeoutError::Timeout => "Web worker timed out",
                RecvTimeoutError::Disconnected => "Web worker stopped",
            })?
            .map_err(|e| e.to_string())
    }
}

fn exchange(
    input: &mut impl Write,
    output: &mut impl BufRead,
    request: &Value,
) -> io::Result<Value> {
    serde_json::to_writer(&mut *input, request)?;
    input.write_all(b"\n")?;
    input.flush()?;
    let mut line = Vec::new();
    if output.take(MAX_REPLY).read_until(b'\n', &mut line)? == 0 {
        return Err(io::Error::other(
            "Web worker timed out or exited. Check Node, npm ci and Chromium.",
        ));
    }
    if !line.ends_with(b"\n") {
        return Err(io::Error::other(
            "Incomplete or oversized web worker response",
        ));
    }
    Ok(serde_json::from_slice(&line)?)
}

struct Cached {
    key: Value,
    bytes: usize,
    image: Arc<Preview>,
}
#[derive(Default)]
struct Pool {
    worker: Option<Worker>,
    recent: VecDeque<Cached>,
    bytes: usize,
}
impl Pool {
    fn recent(&mut self, document: &Value) -> Option<Arc<Preview>> {
        let index = self.recent.iter().position(|v| v.key == *document)?;
        let hit = self.recent.remove(index)?;
        let image = hit.image.clone();
        self.recent.push_back(hit);
        Some(image)
    }

    fn call(&mut self, request: &Value) -> Result<Value, String> {
        self.call_with(request, WORKER_TIMEOUT, Worker::new)
    }

    fn call_with(
        &mut self,
        request: &Value,
        timeout: Duration,
        start: impl FnOnce() -> Result<Worker, String>,
    ) -> Result<Value, String> {
        // A failed exchange invalidates this pair of pipes. Never retry an
        // input event or let a late response satisfy the next request.
        let deadline = Instant::now() + timeout;
        let mut worker = match self.worker.take() {
            Some(worker) => worker,
            None => start()?,
        };
        let mut result = worker.send(request, deadline)?;
        let reply = if let Some(message) = result["error"].as_str() {
            // A reported project error leaves the protocol in sync.
            Err(message.to_owned())
        } else if let Some(data) = result.get_mut("data") {
            Ok(data.take())
        } else {
            return Err("Invalid web worker response".into());
        };
        self.worker = Some(worker);
        reply
    }
}
pub struct Thumbnail {
    document: Value,
    target: (u32, u32),
}

impl Thumbnail {
    pub fn new(
        mut document: Value,
        width: u32,
        height: u32,
        target: (u32, u32),
        project: u64,
    ) -> Result<Self, String> {
        dimensions(&mut document, width, height, target)?;
        document["previewProject"] = project.to_string().into();
        Ok(Self { document, target })
    }
}

#[derive(Clone)]
pub struct Renderer(Arc<Mutex<Pool>>);
impl Default for Renderer {
    fn default() -> Self {
        static POOL: OnceLock<Renderer> = OnceLock::new();
        POOL.get_or_init(Self::independent).clone()
    }
}
impl Renderer {
    /// A dedicated browser pipe. Dropping the last handle stops its worker.
    pub fn independent() -> Self {
        Self(Arc::default())
    }

    /// An independent queue keeps pointer input responsive during bulk validation.
    pub fn live() -> Self {
        static LIVE: OnceLock<Renderer> = OnceLock::new();
        LIVE.get_or_init(Self::independent).clone()
    }

    pub fn request(&self, request: &Value) -> Result<Value, String> {
        self.0.lock().map_err(|_| "Renderer stopped")?.call(request)
    }
    pub fn render(&self, source: &str, width: u32, height: u32) -> Output {
        self.render_at(source, width, height, (width, height))
    }
    pub fn render_at(&self, source: &str, width: u32, height: u32, target: (u32, u32)) -> Output {
        if source.len() > 65536 {
            return Err("Source exceeds 64 KiB".into());
        }
        let source = if source.is_empty() {
            "export default function Empty(){return null}"
        } else {
            source
        };
        self.web(
            json!({"entry":"frames/0.tsx","files":{"frames/0.tsx":source}}),
            width,
            height,
            target,
        )
    }
    pub fn web(&self, document: Value, width: u32, height: u32, target: (u32, u32)) -> Output {
        self.capture(document, width, height, target)?
            .ok_or_else(|| "Missing preview".into())
    }
    /// Publishing already renders the full frame. Reuse those pixels when
    /// available, without waiting behind another MCP operation.
    pub fn recent(
        &self,
        mut document: Value,
        width: u32,
        height: u32,
        target: (u32, u32),
    ) -> Option<Arc<Preview>> {
        dimensions(&mut document, width, height, target).ok()?;
        self.0.try_lock().ok()?.recent(&document)
    }

    /// One browser, independent sandboxed pages. Bound each turn so a pan
    /// can change the next set of documents before they reach Chromium.
    pub fn thumbnails(&self, jobs: Vec<Thumbnail>) -> Vec<Output> {
        let mut items = Vec::new();
        let mut targets = Vec::new();
        for job in jobs {
            items.push(job.document);
            targets.push(job.target);
        }
        let reply = self.request(&json!({"op":"thumbnails","items":items}));
        targets
            .into_iter()
            .enumerate()
            .map(|(i, target)| {
                let row = &reply.as_ref().map_err(Clone::clone)?[i];
                if let Some(message) = row["error"].as_str() {
                    return Err(message.to_owned());
                }
                pixels(&row["data"], target)
            })
            .collect()
    }

    pub fn live_pixels(
        &self,
        mut document: Value,
        w: u32,
        h: u32,
    ) -> Result<Option<Arc<Preview>>, String> {
        document["changesOnly"] = true.into();
        self.capture(document, w, h, (w, h))
    }
    fn capture(
        &self,
        mut document: Value,
        width: u32,
        height: u32,
        target: (u32, u32),
    ) -> Result<Option<Arc<Preview>>, String> {
        dimensions(&mut document, width, height, target)?;
        let mut pool = self.0.lock().map_err(|_| "Renderer stopped")?;
        let cacheable = document["session"].is_null();
        if cacheable && let Some(image) = pool.recent(&document) {
            return Ok(Some(image));
        }
        let data = pool.call(&document)?;
        if data.is_null() {
            return Ok(None);
        }
        let image = pixels(&data, target)?;
        if cacheable {
            let bytes = image.png.len() + image.rgba.len() + document.to_string().len();
            pool.bytes += bytes;
            pool.recent.push_back(Cached {
                key: document,
                bytes,
                image: image.clone(),
            });
            while (pool.recent.len() > 128 || pool.bytes > 96 << 20)
                && let Some(item) = pool.recent.pop_front()
            {
                pool.bytes -= item.bytes
            }
        }
        Ok(Some(image))
    }
}

fn dimensions(
    document: &mut Value,
    width: u32,
    height: u32,
    target: (u32, u32),
) -> Result<(), String> {
    if !(1..=8192).contains(&width)
        || !(1..=8192).contains(&height)
        || width * height > 1 << 24
        || !(1..=width).contains(&target.0)
        || !(1..=height).contains(&target.1)
    {
        return Err("Invalid frame dimensions".into());
    }
    document["width"] = width.into();
    document["height"] = height.into();
    document["target"] = json!(target);
    Ok(())
}

fn pixels(data: &Value, target: (u32, u32)) -> Output {
    let png = STANDARD
        .decode(data.as_str().ok_or("Missing preview")?)
        .map_err(|e| e.to_string())?;
    let image = Arc::new(Preview {
        rgba: decode(&png, target)?,
        png,
    });
    Ok(image)
}

fn decode(bytes: &[u8], target: (u32, u32)) -> Result<Vec<u8>, String> {
    let mut reader = png::Decoder::new(Cursor::new(bytes))
        .read_info()
        .map_err(|e| e.to_string())?;
    let mut raw = vec![0; reader.output_buffer_size().ok_or("Oversized PNG")?];
    let frame = reader.next_frame(&mut raw).map_err(|e| e.to_string())?;
    let channels = match frame.color_type {
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Grayscale | png::ColorType::Indexed | png::ColorType::GrayscaleAlpha => {
            return Err("Expected RGB preview".into());
        }
    };
    let (w, h) = (target.0 as usize, target.1 as usize);
    let mut pixels = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        let row = (y * frame.height as usize / h) * frame.width as usize;
        for x in 0..w {
            let offset = (row + x * frame.width as usize / w) * channels;
            pixels.extend_from_slice(&raw[offset..offset + 3]);
            pixels.push(if channels == 4 { raw[offset + 3] } else { 255 });
        }
    }
    Ok(pixels)
}

pub fn document(
    number: u64,
    source: &str,
    deps: &std::collections::BTreeMap<String, Arc<str>>,
) -> Value {
    let entry = format!("frames/{number}.tsx");
    let mut files = serde_json::Map::new();
    for (name, source) in deps {
        files.insert(name.clone(), Value::String(source.to_string()));
    }
    let source = if source.is_empty() {
        "export default function Empty(){return null}"
    } else {
        source
    };
    files.insert(entry.clone(), Value::String(source.into()));
    json!({"entry":entry,"files":files})
}

#[cfg(test)]
mod tests {
    use super::{Pool, WORKER_TIMEOUT, Worker};
    use serde_json::{Value, json};
    use std::{
        process::Command,
        time::{Duration, Instant},
    };

    // Real pipes, no browser or project files. Block Node's event loop just
    // like a synchronous checker, with a fallback exit if the test regresses.
    fn fixture() -> Result<Worker, String> {
        Worker::spawn(Command::new("node").arg("-e").arg(
            r#"
            const {writeSync} = require('node:fs');
            const lines = require('node:readline').createInterface({input: process.stdin});
            let count = 0;
            lines.on('line', line => {
                const op = JSON.parse(line).op;
                count++;
                if (op === 'invalid') return writeSync(1, '{"error":"TS error"}\n');
                if (op === 'malformed') return writeSync(1, '{}\n');
                if (op === 'exit') process.exit(1);
                if (op === 'validate') writeSync(1, '{"data":');
                else writeSync(1, JSON.stringify({data: count}) + '\n');
                if (op === 'validate' || op === 'stop-reading') {
                    Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 6000);
                    process.exit(1);
                }
            });
        "#,
        ))
    }

    fn assert_timeout(first: &str, request: Value) -> Result<(), String> {
        let mut pool = Pool::default();
        assert_eq!(
            pool.call_with(&json!({"op":first}), WORKER_TIMEOUT, fixture)?,
            1
        );
        let start = Instant::now();
        let reply = pool.call_with(&request, Duration::from_millis(500), fixture);
        assert!(
            start.elapsed() < Duration::from_secs(3),
            "elapsed {:?}, reply {reply:?}",
            start.elapsed()
        );
        assert_eq!(reply, Err("Web worker timed out".into()));
        assert!(pool.worker.is_none());
        assert_eq!(pool.call_with(&json!({}), WORKER_TIMEOUT, fixture)?, 1);
        Ok(())
    }

    #[test]
    fn idle_worker_can_clean_up_on_eof() -> Result<(), String> {
        let marker = std::env::temp_dir().join(format!("hoop-worker-{}", std::process::id()));
        let mut worker = Worker::spawn(
            Command::new("node")
                .arg("-e")
                .arg(
                    r#"process.stdin.once('data',()=>console.log('{"data":true}'));
            process.stdin.on('end',()=>require('node:fs').writeFileSync(process.argv[1],'done'));"#,
                )
                .arg(&marker),
        )?;
        worker.send(&json!({}), Instant::now() + WORKER_TIMEOUT)?;
        drop(worker);
        assert_eq!(
            std::fs::read_to_string(&marker).as_deref().ok(),
            Some("done")
        );
        std::fs::remove_file(marker).map_err(|e| e.to_string())
    }

    #[test]
    fn wall_timeout_interrupts_partial_reply_and_restarts() -> Result<(), String> {
        assert_timeout("ready", json!({"op":"validate"}))
    }

    #[test]
    fn wall_timeout_interrupts_full_input_pipe_and_restarts() -> Result<(), String> {
        assert_timeout("stop-reading", json!({"source":"x".repeat(4 << 20)}))
    }

    #[test]
    fn only_transport_failures_discard_the_worker() -> Result<(), String> {
        let mut pool = Pool::default();
        let mut call = |op| pool.call_with(&json!({"op":op}), WORKER_TIMEOUT, fixture);
        assert_eq!(call("invalid"), Err("TS error".into()));
        assert_eq!(call("ready")?, 2);
        assert!(call("malformed").is_err());
        assert_eq!(call("ready")?, 1);
        assert!(call("exit").is_err());
        assert_eq!(call("ready")?, 1);
        Ok(())
    }
}
