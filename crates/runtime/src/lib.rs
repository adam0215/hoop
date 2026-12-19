//! Shared, bounded preview worker for the desktop and MCP. Call from a background
//! task: a cache miss runs a JS/TS function body returning an SVG string.
//! The guest has no host bindings, module loader, filesystem, network or DOM.
use oxc_allocator::Allocator;
use oxc_codegen::Codegen;
use oxc_parser::Parser;
use oxc_semantic::SemanticBuilder;
use oxc_span::SourceType;
use oxc_transformer::{TransformOptions, Transformer};
use resvg::{tiny_skia, usvg};
use rquickjs::{Context, Runtime};
use std::{
    collections::VecDeque,
    path::Path,
    sync::{
        Arc, OnceLock,
        mpsc::{SyncSender, sync_channel},
    },
    time::{Duration, Instant},
};

#[derive(Debug)]
pub struct Preview {
    pub png: Vec<u8>,
    /// Straight alpha, row-major.
    pub rgba: Vec<u8>,
}
type Output = Result<Arc<Preview>, String>;
struct Job {
    source: String,
    size: (u32, u32),
    target: (u32, u32),
    reply: SyncSender<Output>,
}

#[derive(Clone)]
pub struct Renderer {
    queue: Result<SyncSender<Job>, String>,
}

impl Default for Renderer {
    fn default() -> Self {
        static QUEUE: OnceLock<Result<SyncSender<Job>, String>> = OnceLock::new();
        let queue = QUEUE.get_or_init(|| {
            let (tx, rx) = sync_channel::<Job>(4);
            std::thread::Builder::new()
                .name("hoop-preview".into())
                .stack_size(32 << 20)
                .spawn(move || {
                    let mut worker = Worker::new();
                    for job in rx {
                        let _ = job.reply.send(worker.run(job.source, job.size, job.target));
                    }
                })
                .map_err(|e| e.to_string())?;
            Ok(tx)
        });
        Self {
            queue: queue.clone(),
        }
    }
}

impl Renderer {
    pub fn render(&self, source: &str, width: u32, height: u32) -> Output {
        self.render_at(source, width, height, (width, height))
    }

    /// Downsample at rasterization time. The frame program and SVG layout
    /// always receive the original dimensions, even for a small preview.
    pub fn render_at(&self, source: &str, width: u32, height: u32, target: (u32, u32)) -> Output {
        if !(1..=8192).contains(&width) || !(1..=8192).contains(&height) || width * height > 1 << 24
        {
            return Err("Invalid frame dimensions (limit 8192 per side and 16 megapixels)".into());
        }
        if !(1..=width).contains(&target.0) || !(1..=height).contains(&target.1) {
            return Err("Invalid preview dimensions".into());
        }
        if source.len() > 65536 {
            return Err("Frame source exceeds 64 KiB".into());
        }
        let (reply, result) = sync_channel(1);
        self.queue
            .as_ref()
            .map_err(Clone::clone)?
            .send(Job {
                source: source.into(),
                size: (width, height),
                target,
                reply,
            })
            .map_err(|_| "Preview worker unavailable")?;
        result.recv().map_err(|_| "Preview worker stopped")?
    }
}

struct Cached {
    source: String,
    size: (u32, u32),
    target: (u32, u32),
    js: Arc<str>,
    preview: Arc<Preview>,
}

struct Worker {
    fonts: usvg::FontdbResolver,
    recent: VecDeque<Cached>,
}

impl Worker {
    fn new() -> Self {
        Self {
            fonts: usvg::FontdbResolver::new(|| {
                // Some fontconfig aliases point at unavailable families. Resolve
                // generic names against the faces actually installed.
                let mut db = usvg::fontdb::Database::new();
                db.load_system_fonts();
                let available = |name: &&str| {
                    db.faces()
                        .any(|face| face.families.iter().any(|f| f.0 == *name))
                };
                let sans = [
                    "Helvetica Neue",
                    "Arial",
                    "Liberation Sans",
                    "DejaVu Sans",
                    "Noto Sans",
                ]
                .into_iter()
                .find(available);
                let serif = [
                    "Times New Roman",
                    "Liberation Serif",
                    "DejaVu Serif",
                    "Noto Serif",
                ]
                .into_iter()
                .find(available);
                if let Some(name) = sans {
                    db.set_sans_serif_family(name);
                }
                if let Some(name) = serif.or(sans) {
                    db.set_serif_family(name);
                }
                db
            }),
            recent: VecDeque::new(),
        }
    }

    fn run(&mut self, source: String, size: (u32, u32), target: (u32, u32)) -> Output {
        if let Some(i) = self
            .recent
            .iter()
            .position(|e| e.size == size && e.target == target && e.source == source)
            && let Some(entry) = self.recent.remove(i)
        {
            let preview = entry.preview.clone();
            self.recent.push_front(entry);
            return Ok(preview);
        }
        let mut pixels = tiny_skia::Pixmap::new(target.0, target.1).ok_or("Invalid image size")?;
        let js = if source.trim().is_empty() {
            pixels.fill(tiny_skia::Color::WHITE);
            Arc::from("")
        } else {
            let js = match self.recent.iter().find(|e| e.source == source) {
                Some(e) => e.js.clone(),
                None => Arc::from(compile(&source)?),
            };
            let svg = execute(&js, size)?;
            paint(&self.fonts, &svg, size, &mut pixels)?;
            js
        };
        let png = pixels.encode_png().map_err(|e| e.to_string())?;
        let preview = Arc::new(Preview {
            png,
            rgba: pixels.take_demultiplied(),
        });
        self.recent.push_front(Cached {
            source,
            size,
            target,
            js,
            preview: preview.clone(),
        });
        let mut bytes = 0;
        let keep = self
            .recent
            .iter()
            .take(128)
            .take_while(|e| {
                bytes += e.source.capacity()
                    + e.js.len()
                    + e.preview.png.capacity()
                    + e.preview.rgba.capacity();
                bytes <= 96 << 20
            })
            .count();
        self.recent.truncate(keep);
        Ok(preview)
    }
}

fn compile(source: &str) -> Result<String, String> {
    let arena = Allocator::default();
    let body = format!("function variant(width, height) {{\n{source}\n}}");
    let parsed = Parser::new(&arena, &body, SourceType::ts()).parse();
    if let Some(error) = parsed.diagnostics.first() {
        return Err(format!("Invalid frame code: {error}"));
    }
    let mut program = parsed.program;
    let semantic = SemanticBuilder::new().build(&program);
    if let Some(error) = semantic.diagnostics.first() {
        return Err(format!("Invalid frame code: {error}"));
    }
    let result = Transformer::new(
        &arena,
        Path::new("variant.ts"),
        &TransformOptions::default(),
    )
    .build_with_scoping(semantic.semantic.into_scoping(), &mut program);
    if let Some(error) = result.diagnostics.first() {
        return Err(format!("Cannot transform frame: {error}"));
    }
    Ok(Codegen::new().build(&program).code)
}

fn execute(js: &str, (width, height): (u32, u32)) -> Result<String, String> {
    // Drop the whole heap after each miss, including pending jobs and guest globals.
    let vm = Runtime::new().map_err(|e| e.to_string())?;
    vm.set_memory_limit(16 << 20);
    vm.set_max_stack_size(512 << 10);
    let deadline = Instant::now() + Duration::from_millis(200);
    vm.set_interrupt_handler(Some(Box::new(move || Instant::now() >= deadline)));
    let context = Context::full(&vm).map_err(|e| e.to_string())?;
    let svg = context
        .with(|ctx| ctx.eval::<String, _>(format!("{js}\nvariant({width}, {height})")))
        .map_err(|e| {
            if Instant::now() >= deadline {
                "Frame execution timed out".into()
            } else {
                format!("Frame must return an SVG string: {e}")
            }
        })?;
    if svg.len() > 1 << 20 {
        return Err("SVG exceeds 1 MiB".into());
    }
    Ok(svg)
}

fn paint(
    fonts: &usvg::FontdbResolver,
    svg: &str,
    size: (u32, u32),
    pixels: &mut tiny_skia::Pixmap,
) -> Result<(), String> {
    use usvg::roxmltree::{Document, ParsingOptions};
    let doc = Document::parse_with_options(
        svg,
        ParsingOptions {
            nodes_limit: 8192,
            ..Default::default()
        },
    )
    .map_err(|e| format!("Invalid SVG: {e}"))?;
    if !doc
        .root_element()
        .has_tag_name(("http://www.w3.org/2000/svg", "svg"))
    {
        return Err("Expected <svg xmlns=\"http://www.w3.org/2000/svg\">".into());
    }
    for node in doc.descendants() {
        let tag = node.tag_name().name();
        if node.has_attribute("filter")
            || node.attribute("style").is_some_and(|css| {
                css.split(';').any(|declaration| {
                    declaration
                        .split_once(':')
                        .is_some_and(|(key, _)| key.trim().eq_ignore_ascii_case("filter"))
                })
            })
        {
            return Err("Unsupported SVG filter".into());
        }
        if matches!(
            tag,
            "filter" | "use" | "pattern" | "image" | "foreignObject" | "script" | "marker"
        ) {
            return Err(format!("Unsupported SVG element: {tag}"));
        }
    }
    let options = usvg::Options {
        max_depth: 64,
        font_family: "sans-serif".into(),
        default_size: usvg::Size::from_wh(size.0 as f32, size.1 as f32).ok_or("Invalid size")?,
        ..Default::default()
    };
    let resolvers = usvg::Resolvers {
        font: fonts,
        image_href: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _, _| None),
            resolve_string: Box::new(|_, _, _| None),
        },
    };
    let tree = usvg::Tree::from_xmltree(&doc, &options, &resolvers).map_err(|e| e.to_string())?;
    // CSS functions can create filters even in documents without a filter element.
    if !tree.filters().is_empty() {
        return Err("Unsupported SVG filter".into());
    }
    let transform = tiny_skia::Transform::from_scale(
        pixels.width() as f32 / tree.size().width(),
        pixels.height() as f32 / tree.size().height(),
    );
    resvg::render(&tree, transform, &mut pixels.as_mut());
    Ok(())
}
