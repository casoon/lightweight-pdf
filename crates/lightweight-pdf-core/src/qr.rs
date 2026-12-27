//! `Qr` element: a QR code drawn as vector paths (one filled rectangle
//! per run of dark modules, no raster). The data is encoded at layout
//! time by `lightweight-pdf-layout`; this type only carries the options.

use crate::style::{Color, Common};

/// Error-correction level: how much damage a code survives, at the cost
/// of more modules (a bigger or denser code for the same data).
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize), serde(rename_all = "snake_case"))]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum QrEcc {
    /// About 7% of the code can be restored.
    Low,
    /// About 15% (default).
    #[default]
    Medium,
    /// About 25%.
    Quartile,
    /// About 30%.
    High,
}

#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(deny_unknown_fields, default)
)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Clone, Debug)]
pub struct Qr {
    /// The text to encode (a URL, an EPC/GiroCode payload, ...).
    #[cfg_attr(feature = "serde", serde(deserialize_with = "crate::text_value::required"))]
    pub data: String,
    /// Side length of the whole square in points, quiet zone included.
    /// Shrinks to fit when the available box is smaller.
    pub size: f32,
    pub ecc: QrEcc,
    /// Blank border in modules. The QR standard asks for 4; scanners get
    /// unreliable below that unless the surroundings are plain.
    pub quiet_zone: u8,
    /// Colour of the dark modules.
    pub color: Color,
    /// Alternate text for the code (issue #27), like `Image::alt`.
    #[cfg_attr(feature = "serde", serde(deserialize_with = "crate::text_value::optional"))]
    pub alt: Option<String>,
    /// `common.background` fills the whole square including the quiet zone.
    pub common: Common,
}

impl Default for Qr {
    fn default() -> Self {
        Qr {
            data: String::new(),
            size: 100.0,
            ecc: QrEcc::default(),
            quiet_zone: 4,
            color: Color::BLACK,
            alt: None,
            common: Common::default(),
        }
    }
}

impl Qr {
    pub fn new(data: impl Into<String>) -> Self {
        Qr {
            data: data.into(),
            ..Self::default()
        }
    }

    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    pub fn ecc(mut self, ecc: QrEcc) -> Self {
        self.ecc = ecc;
        self
    }

    pub fn quiet_zone(mut self, modules: u8) -> Self {
        self.quiet_zone = modules;
        self
    }

    pub fn color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }

    pub fn alt(mut self, alt: impl Into<String>) -> Self {
        self.alt = Some(alt.into());
        self
    }

    pub fn background(mut self, color: Color) -> Self {
        self.common.background = Some(color);
        self
    }
}
