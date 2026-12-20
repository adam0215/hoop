//! Annotate the exact preview the user reviewed. The original preview and cache
//! remain untouched. Numbering follows the same stable order as the metadata.
use base64::{Engine, engine::general_purpose::STANDARD};
use hoop_core::{Frame, library::Comment};
use hoop_runtime::Renderer;

pub(super) struct FrameImage {
    number: u64,
    source: hoop_core::library::Metadata,
    width: u32,
    height: u32,
    marks: Vec<Mark>,
}
struct Mark {
    x: i32,
    y: i32,
    area: Option<(i32, i32)>,
}
impl FrameImage {
    pub fn new(f: &Frame, source: &hoop_core::library::Metadata, comments: &[Comment]) -> Self {
        let (_, w, h) = f.bounds.geometry();
        let marks = comments
            .iter()
            .filter(|c| c.frame == f.id)
            .map(|c| Mark {
                x: c.point.x.round() as i32,
                y: c.point.y.round() as i32,
                area: c.area.map(|(w, h)| (w.round() as i32, h.round() as i32)),
            })
            .collect();
        Self {
            number: f.id.number,
            source: source.clone(),
            width: w.round() as u32,
            height: h.round() as u32,
            marks,
        }
    }
    pub fn draw(self, renderer: &Renderer) -> Result<String, String> {
        let doc =
            hoop_runtime::document(self.number, &self.source.content, &self.source.dependencies);
        let preview = renderer.web(doc, self.width, self.height, (self.width, self.height))?;
        if self.marks.is_empty() {
            return Ok(STANDARD.encode(&preview.png));
        }
        let mut canvas = Bitmap {
            pixels: preview.rgba.clone(),
            w: self.width as i32,
            h: self.height as i32,
        };
        for m in &self.marks {
            if let Some((w, h)) = m.area {
                canvas.outline(m.x, m.y, w, h);
            }
        }
        for (i, m) in self.marks.iter().enumerate() {
            canvas.marker(m.x, m.y, i + 1);
        }
        let mut output = Vec::new();
        let mut encoder = png::Encoder::new(&mut output, self.width, self.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        encoder
            .write_header()
            .and_then(|mut w| w.write_image_data(&canvas.pixels))
            .map_err(|e| e.to_string())?;
        Ok(STANDARD.encode(output))
    }
}
const INK: [u8; 4] = [18, 41, 194, 255];
const WHITE: [u8; 4] = [255; 4];
// Three by five bitmap digits stay legible in an offline, fontless build.
const DIGITS: [[u8; 5]; 10] = [
    [7, 5, 5, 5, 7],
    [2, 6, 2, 2, 7],
    [7, 1, 7, 4, 7],
    [7, 1, 7, 1, 7],
    [5, 5, 7, 1, 1],
    [7, 4, 7, 1, 7],
    [7, 4, 7, 5, 7],
    [7, 1, 2, 2, 2],
    [7, 5, 7, 5, 7],
    [7, 5, 7, 1, 7],
];

struct Bitmap {
    pixels: Vec<u8>,
    w: i32,
    h: i32,
}
impl Bitmap {
    fn pixel(&mut self, x: i32, y: i32, rgb: [u8; 4]) {
        if (0..self.w).contains(&x) && (0..self.h).contains(&y) {
            let i = ((y * self.w + x) * 4) as usize;
            self.pixels[i..i + 4].copy_from_slice(&rgb);
        }
    }

    fn outline(&mut self, x: i32, y: i32, w: i32, h: i32) {
        let right = x + w - 1;
        let bottom = y + h - 1;
        for i in 0..3 {
            let color = if i == 0 { WHITE } else { INK };
            for col in x..=right {
                self.pixel(col, y + i, color);
                self.pixel(col, bottom - i, color);
            }
            for row in y..=bottom {
                self.pixel(x + i, row, color);
                self.pixel(right - i, row, color);
            }
        }
    }

    fn marker(&mut self, x: i32, y: i32, number: usize) {
        let digits = number.to_string();
        let half = digits.len() as i32 * 4 - 1;
        let radius = (half + 6).max(12);
        // Keep the label visible near a frame edge. The exact anchor stays in
        // the metadata, with a short line joining the marker and anchor.
        let center = |v: i32, size: i32| {
            if size <= radius * 2 {
                size / 2
            } else {
                v.clamp(radius, size - radius - 1)
            }
        };
        let cx = center(x, self.w);
        let cy = center(y, self.h);
        for n in 0..radius {
            self.pixel(x + (cx - x) * n / radius, y + (cy - y) * n / radius, INK);
        }
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                let d = dx * dx + dy * dy;
                if d <= radius * radius {
                    self.pixel(
                        cx + dx,
                        cy + dy,
                        if d <= (radius - 2).pow(2) { INK } else { WHITE },
                    );
                }
            }
        }
        for (i, d) in digits.bytes().enumerate() {
            for (j, row) in DIGITS[(d - b'0') as usize].iter().enumerate() {
                for k in 0..3 {
                    if row & (4 >> k) == 0 {
                        continue;
                    }
                    for a in 0..2 {
                        for b in 0..2 {
                            self.pixel(
                                cx - half + i as i32 * 8 + 2 * k + a,
                                cy - 5 + j as i32 * 2 + b,
                                WHITE,
                            );
                        }
                    }
                }
            }
        }
    }
}
