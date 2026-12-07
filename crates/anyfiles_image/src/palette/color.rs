//! Colors, palette colors, and their hex and HSL forms.

/// A color with 8-bit sRGB channels and an 8-bit alpha. The channels are not
/// premultiplied.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Color {
    /// The red channel.
    pub r: u8,
    /// The green channel.
    pub g: u8,
    /// The blue channel.
    pub b: u8,
    /// The alpha. 255 is opaque.
    pub a: u8,
}

impl Color {
    /// Transparent black, `(0, 0, 0, 0)`.
    pub const TRANSPARENT: Self = Self::new(0, 0, 0, 0);

    /// Returns the color with the channels `r`, `g`, `b`, and `a`.
    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// Returns the opaque color with the channels `r`, `g`, and `b`.
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self::new(r, g, b, 255)
    }

    /// Returns the color of the 4 bytes `[r, g, b, a]`.
    pub const fn from_rgba(rgba: [u8; 4]) -> Self {
        Self::new(rgba[0], rgba[1], rgba[2], rgba[3])
    }

    /// Returns the bytes `[r, g, b, a]`.
    pub const fn to_rgba(self) -> [u8; 4] {
        [self.r, self.g, self.b, self.a]
    }

    /// Returns the channels as `f64` values `[r, g, b, a]`.
    pub const fn to_f64(self) -> [f64; 4] {
        [self.r as f64, self.g as f64, self.b as f64, self.a as f64]
    }

    /// Returns the color with alpha 255.
    pub const fn opaque(self) -> Self {
        Self::new(self.r, self.g, self.b, 255)
    }

    /// Returns `"#rrggbb"` in lowercase. Leaves out the alpha.
    pub fn hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }

    /// Returns `[h, s, l]` of the color. See [`hsl`].
    pub fn hsl(self) -> [f64; 3] {
        hsl(f64::from(self.r), f64::from(self.g), f64::from(self.b))
    }
}

/// Returns `[h, s, l]` of the channels `r`, `g`, and `b` from 0 to 255, not
/// rounded. The hue is in degrees from 0 up to 360 (0 for a gray); the
/// saturation and the lightness are from 0 to 1.
///
/// The formulas are those of `rgbToHsl` in node-vibrant 4 and colorthief 3:
/// the channels are divided by 255, `l = (max + min) / 2`, and
/// `s = l > 0.5 ? d / (2 - max - min) : d / (max + min)` with
/// `d = max - min`. The hue is the sector divided by 6 and then multiplied by
/// 360, so its rounded value equals theirs.
pub fn hsl(r: f64, g: f64, b: f64) -> [f64; 3] {
    let r = r / 255.0;
    let g = g / 255.0;
    let b = b / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    if max == min {
        return [0.0, 0.0, l];
    }
    let d = max - min;
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    // The order of the cases is the order of the `switch` of node-vibrant.
    let h = if max == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    [h / 6.0 * 360.0, s, l]
}

/// A color of a palette with the number of pixels that it represents.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PaletteColor {
    /// The color.
    pub color: Color,
    /// The number of pixels that the color represents.
    pub population: u64,
}

impl PaletteColor {
    /// Returns a palette color.
    pub const fn new(color: Color, population: u64) -> Self {
        Self { color, population }
    }
}

/// Returns the population of each color divided by the sum of the
/// populations, or 0 for each color when the sum is 0.
pub fn proportions(colors: &[PaletteColor]) -> Vec<f64> {
    let total: u64 = colors.iter().map(|color| color.population).sum();
    colors
        .iter()
        .map(|color| {
            if total == 0 {
                0.0
            } else {
                color.population as f64 / total as f64
            }
        })
        .collect()
}

/// The 226 colors of the Pillow WEB palette, in Pillow's order: 10 black
/// entries, then the 6x6x6 cube of the values 0, 51, 102, 153, 204, and 255
/// with red changing fastest.
pub const WEB_PALETTE: [[u8; 3]; 226] = web_palette();

const fn web_palette() -> [[u8; 3]; 226] {
    let mut palette = [[0; 3]; 226];
    let mut i = 0;
    while i < 216 {
        let r = (i % 6) as u8 * 51;
        let g = (i / 6 % 6) as u8 * 51;
        let b = (i / 36) as u8 * 51;
        palette[10 + i] = [r, g, b];
        i += 1;
    }
    palette
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_is_lowercase() {
        assert_eq!(Color::new(255, 10, 171, 3).hex(), "#ff0aab");
    }

    #[test]
    fn hsl_matches_node_vibrant() {
        let [h, s, l] = Color::rgb(36, 36, 234).hsl();
        assert_eq!(s, 0.8249999999999997);
        assert_eq!(l, (36.0 / 255.0 + 234.0 / 255.0) / 2.0);
        assert_eq!(h, 240.0);
        assert_eq!(Color::rgb(7, 7, 7).hsl(), [0.0, 0.0, 7.0 / 255.0]);
        let [h, _, _] = Color::rgb(255, 0, 1).hsl();
        assert!(h > 359.0 && h < 360.0, "{h}");
    }

    #[test]
    fn web_palette_matches_pillow() {
        assert_eq!(WEB_PALETTE[0], [0, 0, 0]);
        assert_eq!(WEB_PALETTE[9], [0, 0, 0]);
        assert_eq!(WEB_PALETTE[10], [0, 0, 0]);
        assert_eq!(WEB_PALETTE[11], [51, 0, 0]);
        assert_eq!(WEB_PALETTE[16], [0, 51, 0]);
        assert_eq!(WEB_PALETTE[225], [255, 255, 255]);
    }

    #[test]
    fn proportions_of_an_empty_population_are_zero() {
        let colors = [PaletteColor::new(Color::rgb(1, 2, 3), 0); 2];
        assert_eq!(proportions(&colors), [0.0, 0.0]);
        let colors = [
            PaletteColor::new(Color::rgb(1, 2, 3), 1),
            PaletteColor::new(Color::rgb(1, 2, 3), 3),
        ];
        assert_eq!(proportions(&colors), [0.25, 0.75]);
    }
}
