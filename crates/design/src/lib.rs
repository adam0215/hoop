//! Hoop's semantic tokens. Construct once per appearance change.
use rune::{Color, El, IntoPressHandler};
use rune_kit::{Button, ButtonVariant, Kit};

pub struct Theme {
    kit: Kit,
    tokens: Tokens,
}

impl Theme {
    #[must_use]
    pub fn new(dark: bool) -> Self {
        let mut kit = Kit::neutral(dark);
        let palette = chrome::Chrome::new(dark);
        kit.radius.sm = corners::FRAME;
        kit.radius.md = corners::CONTROL;
        kit.ty.ui_medium = typography::TOOLBAR;
        kit.ty.small_medium = typography::FRAME_LABEL;
        kit.c.bg_deep = palette.bg;
        kit.c.bg_base = palette.panel;
        kit.c.border_base = palette.line;
        kit.c.text_muted = palette.muted;
        kit.c.border_focus = palette.fg;
        Self {
            tokens: Tokens::new(&kit, dark),
            kit,
        }
    }

    /// Build when the toolbar changes, outside the live canvas transform.
    pub fn toolbar_button<M>(&self, label: &str, action: impl IntoPressHandler<M>) -> El {
        Button::new(label)
            .variant(ButtonVariant::Ghost)
            .on_press(action)
            .build(&self.kit)
    }

    #[must_use]
    pub fn canvas(&self) -> Color {
        self.tokens.canvas
    }

    #[must_use]
    pub fn selection(&self) -> Color {
        self.tokens.selection
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prepared_preview_retains_pixels_after_cache_drop() -> Result<(), &'static str> {
        let rgba = [255, 0, 0, 255, 0, 255, 0, 255].repeat(128 * 64);
        let image = {
            let cache = rune::ImageCache::new(std::sync::Arc::new(|| {}));
            Preview::warm(&cache, 128, 128, rgba.clone().into()).ok_or("warm")?
        };
        assert_eq!(image.byte_len(), rgba.len() as u64);
        let (_, _, actual) = image.0.to_rgba().ok_or("missing pixels")?;
        assert!(actual == rgba);
        Ok(())
    }

    #[test]
    fn selection_is_distinct_in_both_appearances() {
        for dark in [true, false] {
            let theme = Theme::new(dark);
            let a = theme.canvas().luminance();
            let b = theme.selection().luminance();
            assert!((a.max(b) + 0.05) / (a.min(b) + 0.05) >= 3.);
            assert_ne!(theme.selection(), super::accents::alignment(dark));
        }
    }
}

pub use rune::{Cx, Waker};
pub mod feedback;
pub mod live;

/// Keep Rune builders and visual literals in this crate.
pub struct Surface<'a> {
    world: El,
    tokens: &'a Tokens,
    // Mount the anchored menu after all frames, web inputs and comment pins.
    menu: Option<Box<El>>,
}

/// An immutable handle to a decoded preview. Clones share the pixel backing.
#[derive(Clone)]
pub struct Preview(rune::Pixels);

impl Preview {
    /// Called only on the preview worker. Build mip levels and schedule
    /// texture uploads while the native window is still being created.
    pub fn warm(
        cache: &rune::ImageCache,
        width: u32,
        height: u32,
        rgba: std::sync::Arc<[u8]>,
    ) -> Option<Self> {
        let image = cache.rgba(width, height, rgba);
        image.warm();
        image.wait().ok()?;
        Some(Self(image.pixels().clone()))
    }

    pub fn from_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Option<Self> {
        let bytes = u64::from(width)
            .checked_mul(u64::from(height))?
            .checked_mul(4)?;
        if bytes == 0 || bytes != rgba.len() as u64 {
            return None;
        }
        Some(Self(rune::Pixels::from_rgba(width, height, rgba)))
    }
    pub fn same_image(&self, other: &Self) -> bool {
        self.0.signature() == other.0.signature()
    }

    pub fn byte_len(&self) -> u64 {
        let (w, h) = self.0.size();
        u64::from(w) * u64::from(h) * 4
    }
}

/// Provisional semantic values shared by both appearances.
struct Tokens {
    canvas: Color,
    frame: Color,
    outline: Color,
    selection: Color,
    caption: rune::TextStyle,
    caption_color: Color,
    frame_radius: f32,
    inset: f32,
    outline_width: f32,
}

impl Tokens {
    fn new(kit: &Kit, dark: bool) -> Tokens {
        Tokens {
            canvas: kit.c.bg_deep,
            frame: kit.c.bg_base,
            outline: kit.c.border_base,
            selection: accents::selection(dark),
            caption: kit.ty.small_medium,
            caption_color: kit.c.text_muted,
            frame_radius: kit.radius.sm,
            inset: 8.,
            outline_width: 1.,
        }
    }
}
impl Theme {
    pub fn surface(&self) -> Surface<'_> {
        Surface {
            world: rune::el()
                .w_full()
                .h_full()
                .fill(self.tokens.canvas)
                .clip_soft(0.),
            tokens: &self.tokens,
            menu: None,
        }
    }
}

pub struct Tile<'a> {
    pub key: String,
    pub label: String,
    pub rect: hoop_canvas::ScreenRect,
    pub selected: bool,
    pub preview: Option<&'a Preview>,
}

impl Surface<'_> {
    #[must_use]
    pub fn on_background_press<M>(self, action: impl IntoPressHandler<M>) -> Self {
        Self {
            world: self.world.on_background_press(action),
            ..self
        }
    }

    #[must_use]
    pub fn tile<M>(self, tile: Tile<'_>, action: impl IntoPressHandler<M>) -> Self {
        let tokens = self.tokens;
        let r = tile.rect;
        let [x, y, w, h] = [
            r.origin.x as f32,
            r.origin.y as f32,
            r.width as f32,
            r.height as f32,
        ];
        if ![x, y, w, h].iter().all(|n| n.is_finite()) || w <= 0. || h <= 0. {
            return self;
        }
        let edge = if tile.selected {
            tokens.selection
        } else {
            tokens.outline
        };
        let frame = rune::el()
            .absolute(x, y)
            .size(w, h)
            .key(tile.key)
            .role("button")
            .label(tile.label.clone())
            .focusable(true)
            .on_press(action)
            .radius(tokens.frame_radius)
            .clip_soft(tokens.frame_radius)
            .fill(tokens.frame)
            .border(tokens.outline_width, edge);
        let frame = match tile.preview {
            Some(preview) => frame.pixels(&preview.0),
            None => frame.padding(tokens.inset).child(
                rune::text(tile.label)
                    .font(tokens.caption)
                    .w_full()
                    .truncate()
                    .color(tokens.caption_color),
            ),
        };
        Self {
            world: self.world.child(frame),
            ..self
        }
    }
}

impl From<Surface<'_>> for El {
    fn from(surface: Surface<'_>) -> Self {
        match surface.menu {
            Some(menu) => surface.world.child(*menu),
            None => surface.world,
        }
    }
}

mod accents;
mod corners;
mod icons;
mod typography;
pub const SERIF: &[u8] = include_bytes!("../assets/GeistSerif.ttf");
pub mod chrome;

pub mod board;
pub mod gestures;

pub mod tabs;

pub mod tooltip;
