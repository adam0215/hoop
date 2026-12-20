//! Skogsbryn. Each fill travels with its own contrasting ink.
use hoop_domain::UserId;
use rune::Color;

const LIGHT: [(u32, u32); 8] = [
    (0xdce2ae, 0x3e4b20), // Mossa
    (0xbfd9b7, 0x26492f), // Ormbunke
    (0xa9d2c6, 0x194941), // Gran
    (0xbbcfdc, 0x293f54), // Enbär
    (0xd5c4de, 0x493457), // Slån
    (0xedb6bb, 0x672936), // Lingon
    (0xedb89a, 0x622f1b), // Kanel
    (0xefd18c, 0x563a10), // Bärnsten
];

const DARK: [(u32, u32); 8] = [
    (0x576439, 0xf9f6ce), // Mossa
    (0x385a43, 0xd7f4c8), // Ormbunke
    (0x254c47, 0xc8ebd9), // Gran
    (0x3c5060, 0xd4ebf5), // Enbär
    (0x50425a, 0xf1ddf7), // Slån
    (0x7b3943, 0xffe1dc), // Lingon
    (0x894c32, 0xffe6c7), // Kanel
    (0x805b24, 0xfff0c1), // Bärnsten
];

pub fn avatar(id: UserId, dark: bool) -> (Color, Color) {
    let palette = if dark { &DARK } else { &LIGHT };
    let index = id.0.saturating_sub(1) as usize % palette.len();
    let (fill, ink) = palette[index];
    (Color::srgb(fill), Color::srgb(ink))
}

/// Saturated blue keeps the selection distinct from warm snap guides and hearts.
pub(crate) fn selection(dark: bool) -> Color {
    Color::srgb(if dark { 0x50baff } else { 0x0068ec })
}

/// Kanel and Lingon use the stronger half of the palette on a canvas.
pub(crate) fn alignment(dark: bool) -> Color {
    Color::srgb(if dark { LIGHT[6].0 } else { DARK[6].0 })
}

pub(crate) fn linked(dark: bool) -> Color {
    Color::srgb(if dark { 0x92d6a0 } else { 0x247345 })
}

pub(crate) fn destructive(dark: bool) -> Color {
    Color::srgb(if dark { 0xff807b } else { 0xbf3131 })
}

pub(crate) fn favorite(dark: bool) -> Color {
    Color::srgb(if dark { LIGHT[5].0 } else { DARK[5].0 })
}

#[cfg(test)]
mod tests {
    #[test]
    fn avatar_text_has_sufficient_contrast() {
        for (fill, ink) in super::LIGHT.into_iter().chain(super::DARK) {
            let a = rune::Color::srgb(fill).luminance();
            let b = rune::Color::srgb(ink).luminance();
            assert!((a.max(b) + 0.05) / (a.min(b) + 0.05) >= 4.5);
        }
    }
}
