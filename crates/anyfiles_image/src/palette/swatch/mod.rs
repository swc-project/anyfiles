//! Named swatches that are selected from a palette.

pub(crate) mod colorthief;
pub(crate) mod vibrant;

use crate::error::ImageError;

/// A role of a swatch, with the names of node-vibrant and colorthief.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SwatchRole {
    /// `Vibrant`.
    Vibrant,
    /// `DarkVibrant`.
    DarkVibrant,
    /// `LightVibrant`.
    LightVibrant,
    /// `Muted`.
    Muted,
    /// `DarkMuted`.
    DarkMuted,
    /// `LightMuted`.
    LightMuted,
}

impl SwatchRole {
    /// The roles in the key order of node-vibrant 3.2 and 4.
    pub const ALL: [Self; 6] = [
        Self::Vibrant,
        Self::DarkVibrant,
        Self::LightVibrant,
        Self::Muted,
        Self::DarkMuted,
        Self::LightMuted,
    ];

    /// Returns the name of the role, for example `"DarkVibrant"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Vibrant => "Vibrant",
            Self::DarkVibrant => "DarkVibrant",
            Self::LightVibrant => "LightVibrant",
            Self::Muted => "Muted",
            Self::DarkMuted => "DarkMuted",
            Self::LightMuted => "LightMuted",
        }
    }

    /// Returns the snake_case name of the role, for example `"dark_vibrant"`.
    pub const fn snake_case(self) -> &'static str {
        match self {
            Self::Vibrant => "vibrant",
            Self::DarkVibrant => "dark_vibrant",
            Self::LightVibrant => "light_vibrant",
            Self::Muted => "muted",
            Self::DarkMuted => "dark_muted",
            Self::LightMuted => "light_muted",
        }
    }

    /// Returns the position of the role in [`ALL`](Self::ALL).
    pub const fn index(self) -> usize {
        match self {
            Self::Vibrant => 0,
            Self::DarkVibrant => 1,
            Self::LightVibrant => 2,
            Self::Muted => 3,
            Self::DarkMuted => 4,
            Self::LightMuted => 5,
        }
    }
}

/// A palette color for [`select_swatches`]. The channels are finite numbers
/// from 0 to 255 and can have fractions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SwatchSource {
    /// The red channel.
    pub r: f64,
    /// The green channel.
    pub g: f64,
    /// The blue channel.
    pub b: f64,
    /// The population, a finite number of 0 or more.
    pub population: f64,
}

/// A color that was selected for a role.
#[derive(Clone, Debug, PartialEq)]
pub struct Swatch {
    /// The red channel, as node-vibrant's `hex` treats it: `trunc(r)`.
    pub r: u8,
    /// The green channel: `trunc(g)`.
    pub g: u8,
    /// The blue channel: `trunc(2^24 + b) - 2^24`.
    pub b: u8,
    /// `[h, s, l]` of the unrounded channels, with the hue in degrees.
    pub hsl: [f64; 3],
    /// The population of the source color, or 0 for a derived swatch.
    pub population: f64,
    /// The population divided by the sum of the populations of the palette,
    /// or 0 when that sum is 0.
    pub proportion: f64,
    /// The color for title text on this color.
    pub title_text_color: &'static str,
    /// The color for body text on this color.
    pub body_text_color: &'static str,
    /// True when node-vibrant derived the swatch from another role.
    pub derived: bool,
}

/// The targets and weights of the node-vibrant generator. The defaults are
/// those of node-vibrant 4.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SwatchTargets {
    /// `targetDarkLuma`.
    pub target_dark_luma: f64,
    /// `maxDarkLuma`.
    pub max_dark_luma: f64,
    /// `minLightLuma`.
    pub min_light_luma: f64,
    /// `targetLightLuma`.
    pub target_light_luma: f64,
    /// `minNormalLuma`.
    pub min_normal_luma: f64,
    /// `targetNormalLuma`.
    pub target_normal_luma: f64,
    /// `maxNormalLuma`.
    pub max_normal_luma: f64,
    /// `targetMutesSaturation`.
    pub target_mutes_saturation: f64,
    /// `maxMutesSaturation`.
    pub max_mutes_saturation: f64,
    /// `targetVibrantSaturation`.
    pub target_vibrant_saturation: f64,
    /// `minVibrantSaturation`.
    pub min_vibrant_saturation: f64,
    /// `weightSaturation`.
    pub weight_saturation: f64,
    /// `weightLuma`.
    pub weight_luma: f64,
    /// `weightPopulation`.
    pub weight_population: f64,
}

impl Default for SwatchTargets {
    fn default() -> Self {
        vibrant::DEFAULT_TARGETS
    }
}

/// The generator that selects the swatches.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum SwatchGenerator {
    /// The default generator of node-vibrant 4, with its targets.
    NodeVibrant(SwatchTargets),
    /// `classifySwatches` of colorthief 3.5.
    Colorthief3,
}

impl Default for SwatchGenerator {
    fn default() -> Self {
        Self::NodeVibrant(SwatchTargets::default())
    }
}

/// The swatch of each role, in the order of [`SwatchRole::ALL`].
pub type Swatches = [Option<Swatch>; 6];

/// Selects the swatches from a palette. An empty palette gives no swatch.
pub fn select_swatches(
    palette: &[SwatchSource],
    generator: &SwatchGenerator,
) -> Result<Swatches, ImageError> {
    vibrant::validate(palette)?;
    match generator {
        SwatchGenerator::NodeVibrant(targets) => Ok(vibrant::select_validated(palette, targets)),
        SwatchGenerator::Colorthief3 => colorthief::select(palette),
    }
}
