//! Bridges `lightweight-pdf-fonts::FontData` to `lightweight-pdf-layout::FontResolver`
//! (ADR-010: "Font-Bridge liegt an der Facade"). `FontRegistry` is a
//! dynamic `FontKey -> RegisteredFont` map (`register()`/`register_named()`
//! register arbitrary keys, not just `SANS_REGULAR`/`SANS_BOLD`). Two
//! convenience constructors cover the common case: `with_defaults()`
//! (bundled Source Sans 3 regular/bold, needs the `default-fonts` feature)
//! and `with_fonts()` (caller-supplied regular/bold bytes, always
//! available).
//!
//! Two lookups, two different jobs: `entry()` (used by the `FontResolver`
//! impl below, i.e. every width/wrap calculation during layout) falls
//! back to the registry's default key (or, without one, to any registered
//! font) when `key` was never registered —
//! layout has no error channel, and a fallback width is the only way it
//! can keep going at all. `get()` (used by `render::text::embed_fonts`,
//! once layout is done and every font actually referenced is known) does
//! *not* fall back: a key nothing was ever registered under there turns
//! into `RenderError::MissingFont`, not a silently wrong embedded font.

use lightweight_pdf_core::{Element, ElementMeasurement, FontKey, TextMeasurement, TextStyle};
use lightweight_pdf_fonts::{EmbeddedFontMetrics, FontData, FontError};
use lightweight_pdf_layout::{FontMetrics, FontResolver};

// Crate-local copy (not the repo-root `assets/fonts/`): `cargo package`
// only bundles files inside the crate's own directory, so a path reaching
// outside it (`../../../assets/...`) silently drops the font files from
// the published tarball — verified missing via `cargo publish --dry-run`,
// which fails the packaged crate's own build with a "file not found" once
// it's extracted and compiled in isolation. The repo-root copy stays too
// (used by `lightweight-pdf-fonts`' own tests and referenced from
// `README.md`), so this does duplicate ~860KB — the accepted cost of a
// crate that must be self-contained once published.
#[cfg(feature = "default-fonts")]
const SANS_REGULAR_BYTES: &[u8] = include_bytes!("../assets/fonts/SourceSans3-Regular.ttf");
#[cfg(feature = "default-fonts")]
const SANS_BOLD_BYTES: &[u8] = include_bytes!("../assets/fonts/SourceSans3-Bold.ttf");
#[cfg(feature = "default-fonts-medium")]
const SANS_MEDIUM_BYTES: &[u8] = include_bytes!("../assets/fonts/SourceSans3-Medium.ttf");

/// Local newtype so `lightweight-pdf-layout`'s `FontMetrics` trait (foreign to this
/// crate) can be implemented for `lightweight-pdf-fonts`' metrics type (also
/// foreign) — Rust's orphan rules require the trait *or* the type to be
/// local, so a thin local wrapper is the standard way to bridge two
/// external crates without either depending on the other.
struct MetricsAdapter(pub(crate) EmbeddedFontMetrics);

impl FontMetrics for MetricsAdapter {
    fn advance(&self, ch: char) -> f32 {
        // Fallback width for characters the font has no glyph for: roughly
        // a notdef-box width, keeps wrapping usable rather than panicking.
        // The layout crate surfaces the miss itself via `has_glyph()` /
        // `LayoutWarningKind::MissingGlyph`, so this no longer fails silently.
        self.0.advance_1000(ch).unwrap_or(500.0)
    }

    fn ascent(&self) -> f32 {
        self.0.ascent
    }

    fn descent(&self) -> f32 {
        self.0.descent
    }

    fn has_glyph(&self, ch: char) -> bool {
        self.0.advance_1000(ch).is_some()
    }
}

pub struct RegisteredFont {
    pub font_data: FontData,
    pub base_font_name: String,
    adapter: MetricsAdapter,
}

impl RegisteredFont {
    fn new(bytes: &[u8], base_font_name: impl Into<String>) -> Result<Self, FontError> {
        let font_data = FontData::load(bytes.to_vec())?;
        let metrics = EmbeddedFontMetrics::from_font_data(&font_data)?;
        Ok(RegisteredFont {
            font_data,
            base_font_name: base_font_name.into(),
            adapter: MetricsAdapter(metrics),
        })
    }

    /// FontDescriptor fields (ascent/descent/cap height/bbox/...) come from
    /// here — the same metrics used for layout, not recomputed separately.
    pub fn metrics(&self) -> &EmbeddedFontMetrics {
        &self.adapter.0
    }
}

pub struct FontRegistry {
    fonts: std::collections::HashMap<FontKey, RegisteredFont>,
    default_key: FontKey,
}

impl FontRegistry {
    pub fn empty() -> Self {
        FontRegistry {
            fonts: std::collections::HashMap::new(),
            default_key: FontKey::SANS_REGULAR,
        }
    }

    #[cfg(feature = "default-fonts")]
    pub fn with_defaults() -> Result<Self, FontError> {
        let mut reg = Self::empty();
        reg.register_named(FontKey::SANS_REGULAR, "SourceSans3-Subset", SANS_REGULAR_BYTES)?;
        reg.register_named(FontKey::SANS_BOLD, "SourceSans3-Bold-Subset", SANS_BOLD_BYTES)?;
        #[cfg(feature = "default-fonts-medium")]
        reg.register_named(FontKey::SANS_MEDIUM, "SourceSans3-Medium-Subset", SANS_MEDIUM_BYTES)?;
        Ok(reg)
    }

    /// Builds a registry from caller-supplied static TrueType `glyf` fonts
    /// (ADR-012, same constraint as the bundled defaults) instead of Source
    /// Sans 3 — always available, independent of the `default-fonts`
    /// feature.
    pub fn with_fonts(regular_bytes: &[u8], bold_bytes: &[u8]) -> Result<Self, FontError> {
        let mut reg = Self::empty();
        reg.register_named(FontKey::SANS_REGULAR, "CustomFont-Regular-Subset", regular_bytes)?;
        reg.register_named(FontKey::SANS_BOLD, "CustomFont-Bold-Subset", bold_bytes)?;
        Ok(reg)
    }

    pub fn register(&mut self, key: FontKey, bytes: &[u8]) -> Result<(), FontError> {
        let name = format!("CustomFont-{}-Subset", key.0);
        self.register_named(key, name, bytes)
    }

    pub fn register_named(&mut self, key: FontKey, name: impl Into<String>, bytes: &[u8]) -> Result<(), FontError> {
        let font = RegisteredFont::new(bytes, name)?;
        self.fonts.insert(key, font);
        Ok(())
    }

    /// Order matches how the facade registers PDF fonts — used to build
    /// resource names (`F1`, `F2`, ...) consistently between PDF font
    /// registration and content-stream references.
    pub fn font_entries(&self) -> Vec<(FontKey, &RegisteredFont)> {
        self.fonts.iter().map(|(&k, v)| (k, v)).collect()
    }

    /// `true` if nothing was ever registered — checked by
    /// `render::render_document` before layout starts, so an empty
    /// registry becomes `RenderError::NoFontsRegistered` instead of
    /// `entry()`'s fallback panicking with nothing to fall back to.
    pub fn is_empty(&self) -> bool {
        self.fonts.is_empty()
    }

    /// Panics if `self` is empty. Safe everywhere it's actually called
    /// (every width/wrap calculation during layout, via `FontResolver`
    /// below) because `render::render_document` rejects an empty
    /// registry up front with `RenderError::NoFontsRegistered`, before
    /// layout — the only caller of `entry()` — ever runs.
    pub fn entry(&self, key: FontKey) -> &RegisteredFont {
        self.fonts
            .get(&key)
            .or_else(|| self.fonts.get(&self.default_key))
            .or_else(|| self.fonts.iter().min_by_key(|(k, _)| **k).map(|(_, font)| font))
            .expect("FontRegistry must contain at least one registered font")
    }

    /// The exact, unfallen-back-to entry for `key` — `None` if nothing was
    /// ever registered under it. Used at embed time
    /// (`render::text::embed_fonts`) to turn a missing weight/style into
    /// `RenderError::MissingFont` instead of silently embedding whatever
    /// `entry()`'s fallback resolved to under the requested key's name.
    pub fn get(&self, key: FontKey) -> Option<&RegisteredFont> {
        self.fonts.get(&key)
    }

    /// Measures `text` styled with `style`, wrapped against `max_width`.
    pub fn measure_text(&self, text: &str, style: &TextStyle, max_width: f32) -> TextMeasurement {
        lightweight_pdf_layout::measure_text(self, text, style, max_width)
    }

    /// Measures `element` (or subtree) against `max_width`.
    pub fn measure_element(&self, element: &Element, max_width: f32) -> ElementMeasurement {
        lightweight_pdf_layout::measure_element(self, element, max_width)
    }
}

impl FontResolver for FontRegistry {
    fn metrics(&self, key: FontKey) -> &dyn FontMetrics {
        &self.entry(key).adapter
    }
}
