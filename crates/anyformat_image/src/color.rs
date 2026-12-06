//! Color conversions that the encoders share.

/// The default background color of an output without alpha.
pub(crate) const WHITE: [u8; 3] = [255, 255, 255];

/// Blends a color channel with the background as pngjs does:
/// `round((1 - a) * background + a * color)` with `a = alpha / 255`.
fn blend(color: u8, alpha: f64, background: u8) -> u8 {
    ((1.0 - alpha) * f64::from(background) + alpha * f64::from(color))
        .round()
        .clamp(0.0, 255.0) as u8
}

/// The gray value of pngjs: `trunc((r + g + b) / 3)`.
pub(crate) const fn gray(r: u8, g: u8, b: u8) -> u8 {
    ((r as u16 + g as u16 + b as u16) / 3) as u8
}

/// Blends RGBA pixels with `background` and removes the alpha channel.
/// Returns RGB samples, or gray samples when `gray_output` is true.
pub(crate) fn flatten(rgba: &[u8], background: [u8; 3], gray_output: bool) -> Vec<u8> {
    let samples = if gray_output { 1 } else { 3 };
    let mut out = Vec::with_capacity(rgba.len() / 4 * samples);
    for pixel in rgba.as_chunks::<4>().0.iter() {
        let alpha = f64::from(pixel[3]) / 255.0;
        let r = blend(pixel[0], alpha, background[0]);
        let g = blend(pixel[1], alpha, background[1]);
        let b = blend(pixel[2], alpha, background[2]);
        if gray_output {
            out.push(gray(r, g, b));
        } else {
            out.extend_from_slice(&[r, g, b]);
        }
    }
    out
}
