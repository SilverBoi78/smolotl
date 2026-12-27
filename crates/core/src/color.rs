/// Straight (not premultiplied) 8-bit colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const CLEAR: Color = Color { r: 0, g: 0, b: 0, a: 0 };

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Color { r, g, b, a: 255 }
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Color { r, g, b, a }
    }

    pub fn to_array(self) -> [u8; 4] {
        [self.r, self.g, self.b, self.a]
    }

    /// `#rrggbb`, or `#rrggbbaa` when not opaque.
    pub fn to_hex(self) -> String {
        let Color { r, g, b, a } = self;
        if a == 255 { format!("#{r:02x}{g:02x}{b:02x}") } else { format!("#{r:02x}{g:02x}{b:02x}{a:02x}") }
    }

    /// Accepts `rgb`, `rrggbb` and `rrggbbaa`, with or without `#`.
    pub fn from_hex(text: &str) -> Option<Self> {
        let t = text.trim().trim_start_matches('#');
        if !t.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let n = u32::from_str_radix(t, 16).ok()?;
        let [b3, b2, b1, b0] = n.to_be_bytes();
        match t.len() {
            3 => {
                let wide = |shift: u32| ((n >> shift) & 0xf) as u8 * 17;
                Some(Color::rgb(wide(8), wide(4), wide(0)))
            }
            6 => Some(Color::rgb(b2, b1, b0)),
            8 => Some(Color::rgba(b3, b2, b1, b0)),
            _ => None,
        }
    }

    fn distance(self, o: Color) -> u32 {
        let d = |a: u8, b: u8| (a as i32 - b as i32).pow(2) as u32;
        d(self.r, o.r) + d(self.g, o.g) + d(self.b, o.b) + d(self.a, o.a)
    }
}

/// How the pixels of a document are to be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorMode {
    /// Each pixel holds its own colour.
    Rgba,
    /// Each pixel holds a palette position, so changing the palette recolours the art.
    Indexed,
}

/// One stored pixel. Its meaning depends on the document's [`ColorMode`], and
/// drawing tools never look inside, so they work the same in both modes.
/// Zero is transparent in both.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct Pixel(pub u32);

/// Pixel values are 8-bit in indexed files, and one is taken by "transparent".
pub const MAX_PALETTE: usize = 255;

impl Pixel {
    pub const CLEAR: Pixel = Pixel(0);

    pub fn encode(color: Color, mode: ColorMode, palette: &[Color]) -> Pixel {
        if color.a == 0 {
            return Pixel::CLEAR;
        }
        match mode {
            ColorMode::Rgba => Pixel(u32::from_le_bytes(color.to_array())),
            ColorMode::Indexed => {
                let nearest = palette.iter().enumerate().min_by_key(|(_, p)| p.distance(color));
                nearest.map_or(Pixel::CLEAR, |(i, _)| Pixel(i as u32 + 1))
            }
        }
    }

    pub fn decode(self, mode: ColorMode, palette: &[Color]) -> Color {
        if self == Pixel::CLEAR {
            return Color::CLEAR;
        }
        match mode {
            ColorMode::Rgba => {
                let [r, g, b, a] = self.0.to_le_bytes();
                Color { r, g, b, a }
            }
            ColorMode::Indexed => palette.get(self.0 as usize - 1).copied().unwrap_or(Color::CLEAR),
        }
    }
}

/// Sweetie 16 by GrafxKid.
pub const DEFAULT_PALETTE: [Color; 16] = [
    Color::rgb(0x1a, 0x1c, 0x2c),
    Color::rgb(0x5d, 0x27, 0x5d),
    Color::rgb(0xb1, 0x3e, 0x53),
    Color::rgb(0xef, 0x7d, 0x57),
    Color::rgb(0xff, 0xcd, 0x75),
    Color::rgb(0xa7, 0xf0, 0x70),
    Color::rgb(0x38, 0xb7, 0x64),
    Color::rgb(0x25, 0x71, 0x79),
    Color::rgb(0x29, 0x36, 0x6f),
    Color::rgb(0x3b, 0x5d, 0xc9),
    Color::rgb(0x41, 0xa6, 0xf6),
    Color::rgb(0x73, 0xef, 0xf7),
    Color::rgb(0xf4, 0xf4, 0xf4),
    Color::rgb(0x94, 0xb0, 0xc2),
    Color::rgb(0x56, 0x6c, 0x86),
    Color::rgb(0x33, 0x3c, 0x57),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trips_and_rejects_nonsense() {
        for c in [Color::rgb(1, 2, 255), Color::rgba(9, 8, 7, 6)] {
            assert_eq!(Color::from_hex(&c.to_hex()), Some(c));
        }
        assert_eq!(Color::from_hex("f0a"), Some(Color::rgb(255, 0, 170)));
        for bad in ["", "#", "12", "12345", "+12345", "ggg", "é12", "123456789"] {
            assert_eq!(Color::from_hex(bad), None, "{bad}");
        }
    }

    #[test]
    fn indexed_pixels_follow_the_palette() {
        let mut palette = vec![Color::rgb(0, 0, 0), Color::rgb(255, 0, 0)];
        let p = Pixel::encode(Color::rgb(250, 10, 0), ColorMode::Indexed, &palette);
        assert_eq!(p, Pixel(2));
        palette[1] = Color::rgb(0, 0, 255);
        assert_eq!(p.decode(ColorMode::Indexed, &palette), palette[1]);
        assert_eq!(Pixel(99).decode(ColorMode::Indexed, &palette), Color::CLEAR);
    }
}
