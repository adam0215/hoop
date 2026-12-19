//! Sommaräng. Each fill travels with its own contrasting ink.
use hoop_domain::UserId;
use rune::Color;

const MEADOW: [(u32, u32); 8] = [
    (0xe58d77, 0x492018), // Vallmo
    (0xeab566, 0x4f300c), // Ringblomma
    (0xe7d472, 0x484011), // Smörblomma
    (0xb2c880, 0x293c16), // Lind
    (0x82bb9c, 0x153b2f), // Salvia
    (0x92b8df, 0x1e354f), // Klint
    (0xb7a1d8, 0x3d2858), // Lupin
    (0xdc9eb6, 0x562338), // Malva
];

pub fn avatar(id: UserId) -> (Color, Color) {
    let index = id.0.saturating_sub(1) as usize % MEADOW.len();
    let (fill, ink) = MEADOW[index];
    (Color::srgb(fill), Color::srgb(ink))
}

#[cfg(test)]
mod tests {
    #[test]
    fn avatar_text_has_sufficient_contrast() {
        for (fill, ink) in super::MEADOW {
            let a = rune::Color::srgb(fill).luminance();
            let b = rune::Color::srgb(ink).luminance();
            assert!((a.max(b) + 0.05) / (a.min(b) + 0.05) >= 4.5);
        }
    }
}
