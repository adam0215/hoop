//! One lazy browser worker shared by desktop and MCP. Only call from background threads.
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    io::{BufRead, BufReader, Cursor, Write},
    process::{Child, ChildStdout, Command, Stdio},
    sync::{Arc, Mutex, OnceLock},
};

#[derive(Debug)]
pub struct Preview {
    pub png: Vec<u8>,
    pub rgba: Vec<u8>,
}
type Output = Result<Arc<Preview>, String>;

struct Worker {
    child: Child,
    reader: BufReader<ChildStdout>,
}
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Worker {
    fn new() -> Result<Self, String> {
        let dir = std::env::var_os("HOOP_WEB_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web"));
        let mut child = Command::new("node")
            .current_dir(dir)
            .arg("--max-old-space-size=512")
            .arg("worker.mjs")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Cannot start Hoop web worker: {e}"))?;
        let reader = BufReader::new(child.stdout.take().ok_or("Missing worker output")?);
        Ok(Self { child, reader })
    }

    fn send(&mut self, request: &Value) -> std::io::Result<Value> {
        let stdin = self
            .child
            .stdin
            .as_mut()
            .ok_or_else(|| std::io::Error::other("Missing worker input"))?;
        serde_json::to_writer(&mut *stdin, request)?;
        stdin.write_all(b"\n")?;
        stdin.flush()?;
        let mut line = String::new();
        if self.reader.read_line(&mut line)? == 0 {
            return Err(std::io::Error::other(
                "Web worker timed out or exited. Check Node, npm ci and Chromium.",
            ));
        }
        Ok(serde_json::from_str(&line)?)
    }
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
    fn call(&mut self, request: &Value) -> Result<Value, String> {
        if self.worker.is_none() {
            self.worker = Some(Worker::new()?);
        }
        let mut result = match self.worker.as_mut().ok_or("No web worker")?.send(request) {
            Ok(value) => value,
            Err(e) => {
                self.worker = None;
                return Err(e.to_string());
            }
        };
        if let Some(message) = result["error"].as_str() {
            return Err(message.into());
        }
        Ok(result["data"].take())
    }
}
#[derive(Clone)]
pub struct Renderer(&'static Mutex<Pool>);
impl Default for Renderer {
    fn default() -> Self {
        static POOL: OnceLock<Mutex<Pool>> = OnceLock::new();
        Self(POOL.get_or_init(Default::default))
    }
}
impl Renderer {
    /// An independent queue keeps pointer input responsive during bulk validation.
    pub fn live() -> Self {
        static LIVE: OnceLock<Mutex<Pool>> = OnceLock::new();
        Self(LIVE.get_or_init(Default::default))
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
        let mut pool = self.0.lock().map_err(|_| "Renderer stopped")?;
        let cacheable = document["session"].is_null();
        if cacheable
            && let Some(i) = pool.recent.iter().position(|v| v.key == document)
            && let Some(hit) = pool.recent.remove(i)
        {
            let image = hit.image.clone();
            pool.recent.push_back(hit);
            return Ok(Some(image));
        }
        let data = pool.call(&document)?;
        if data.is_null() {
            return Ok(None);
        }
        let png = STANDARD
            .decode(data.as_str().ok_or("Missing preview")?)
            .map_err(|e| e.to_string())?;
        let image = Arc::new(Preview {
            rgba: decode(&png, target)?,
            png,
        });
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
