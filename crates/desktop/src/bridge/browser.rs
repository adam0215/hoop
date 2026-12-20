//! Only the playing frame streams live pixels. Static previews have their own
//! worker so graph validation and history prefetch cannot block pointer input.
use hoop_design::{Preview, live::Input};
use hoop_runtime::Renderer;
use hoop_ui::desktop::{Update, WebRequest};
use serde_json::{Value, json};
use std::sync::mpsc::{self, Receiver, SyncSender};

fn encode(input: Input) -> Value {
    match input {
        Input::Pointer(kind, x, y) => json!({"type":kind,"x":x,"y":y}),
        Input::Scroll(x, y, dx, dy) => json!({"type":"scroll","x":x,"y":y,"dx":dx,"dy":dy}),
        Input::Text(text) => json!({"type":"text","text":text}),
        Input::Key(key) => json!({"type":"key","key":key}),
    }
}
type Reply = (u64, Result<Option<Preview>, ()>);
pub struct Stream {
    tx: SyncSender<WebRequest>,
    rx: Receiver<Reply>,
}
impl Stream {
    pub fn new(wake: rune::Waker) -> Self {
        let (tx, jobs) = mpsc::sync_channel::<WebRequest>(8);
        let (out, rx) = mpsc::channel::<Reply>();
        std::thread::spawn(move || {
            let renderer = Renderer::live();
            for req in jobs {
                let session = req.session;
                let key = format!("live-{session}");
                if req.close {
                    let _ = renderer.request(&json!({"op":"close","session":key}));
                    continue;
                }
                let mut doc = if let Some((id, meta)) = req.source {
                    hoop_runtime::document(id.number, &meta.content, &meta.dependencies)
                } else {
                    json!({})
                };
                doc["session"] = Value::String(key);
                doc["event"] = Value::Array(req.events.into_iter().map(encode).collect());
                let (w, h) = req.size;
                let result = match renderer.live_pixels(doc, w, h) {
                    Ok(None) => Ok(None),
                    Ok(Some(p)) => Ok(Preview::from_rgba(w, h, p.rgba.clone())),
                    Err(error) => {
                        eprintln!("Hoop: live preview failed: {error}");
                        Err(())
                    }
                };
                if out.send((session, result)).is_err() {
                    break;
                }
                wake()
            }
        });
        Self { tx, rx }
    }
    pub fn send(&self, req: WebRequest) -> bool {
        self.tx.try_send(req).is_ok()
    }
    pub fn poll(&self) -> Option<Update> {
        let (session, result) = self.rx.try_recv().ok()?;
        Some(Box::new(move |s| s.web_ready(session, result)))
    }
}
