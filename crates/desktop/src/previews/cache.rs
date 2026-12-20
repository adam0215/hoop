use super::{Job, Preview};
use hoop_storage::PreviewCache;
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    sync::Arc,
};

pub fn library_key(path: &str) -> u64 {
    let mut hash = DefaultHasher::new();
    path.hash(&mut hash);
    hash.finish()
}

pub(super) struct Cache {
    pub(super) library: u64,
    pub(super) db: PreviewCache,
}

pub(super) struct Cached {
    pub(super) image: Preview,
    pub(super) rgba: Arc<[u8]>,
}

impl Job {
    pub(super) fn key(&self, library: u64) -> u64 {
        self.key_at(library, self.request.target)
    }

    fn key_at(&self, library: u64, target: (u32, u32)) -> u64 {
        // Bump the format tag when the renderer changes.
        let mut hash = DefaultHasher::new();
        (
            "tsx-rgba-v2",
            env!("CARGO_PKG_VERSION"),
            library,
            self.request.id,
            &self.source.content,
            &self.source.dependencies,
            self.request.layout.0,
            self.request.layout.1,
            target,
            self.request.iteration,
        )
            .hash(&mut hash);
        hash.finish()
    }

    pub(super) fn cached(&self, cache: &Cache, images: &rune::ImageCache) -> Option<Cached> {
        let (w, h) = self.request.target;
        if w == 0 || h == 0 {
            return None;
        }
        let bytes = (w as usize).checked_mul(h as usize)?.checked_mul(4)?;
        let rgba: Arc<[u8]> = cache
            .db
            .get(self.key(cache.library), bytes)
            .or_else(|| {
                // The MCP validator captures full resolution. Supply a bounded
                // placeholder at the requested size until Chromium refreshes it.
                let full = self.request.layout;
                if full == (w, h) || self.request.layout.0 < w || self.request.layout.1 < h {
                    return None;
                }
                let len = (self.request.layout.0 as usize)
                    .checked_mul(self.request.layout.1 as usize)?
                    .checked_mul(4)?;
                let source = cache.db.get(self.key_at(cache.library, full), len)?;
                Some(reduce(source, full, (w, h)))
            })?
            .into();
        // Only the cache worker waits for mip levels and texture preparation.
        let decoded = images.rgba(w, h, rgba.clone());
        decoded.warm();
        decoded.wait().ok()?;
        let image = Preview::from_pixels(decoded.pixels().clone());
        rune::marks::mark("hoop.preview.hit");
        Some(Cached { image, rgba })
    }
}

/// Preview targets follow the same ceil-halved mip levels as the UI.
/// Each pass can safely overwrite the preceding, larger level in place.
pub(super) fn reduce(
    mut pixels: Vec<u8>,
    (mut w, mut h): (u32, u32),
    target: (u32, u32),
) -> Vec<u8> {
    while w > target.0 || h > target.1 {
        let mut dest = 0;
        for y in (0..h).step_by(2) {
            for x in (0..w).step_by(2) {
                let left = (y * w + x) as usize * 4;
                let right = left + if x + 1 < w { 4 } else { 0 };
                let row = if y + 1 < h { w as usize * 4 } else { 0 };
                for c in 0..4 {
                    let sum = u16::from(pixels[left + c])
                        + u16::from(pixels[right + c])
                        + u16::from(pixels[left + row + c])
                        + u16::from(pixels[right + row + c]);
                    pixels[dest] = ((sum + 2) / 4) as u8;
                    dest += 1;
                }
            }
        }
        pixels.truncate(dest);
        w = w.div_ceil(2);
        h = h.div_ceil(2);
    }
    pixels
}

pub(super) fn open_cache(library: u64) -> Option<Cache> {
    let dir = crate::startup::cache()?;
    std::fs::create_dir_all(&dir).ok()?;
    let db = PreviewCache::open(&dir.join("preview-cache.sqlite")).ok()?;
    Some(Cache { library, db })
}
