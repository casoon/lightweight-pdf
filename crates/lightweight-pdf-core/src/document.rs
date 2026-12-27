use crate::element::Element;
use std::rc::Rc;

/// Page formats supported for documents. Dimensions in PDF points (1/72 inch).
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum PageFormat {
    A3,
    A4,
    A5,
    Letter,
    Legal,
    Custom(f32, f32),
}

impl PageFormat {
    /// (width, height) in points, portrait.
    pub fn size(&self) -> (f32, f32) {
        match self {
            PageFormat::A3 => (841.8898, 1190.5512),
            PageFormat::A4 => (595.2756, 841.8898),
            PageFormat::A5 => (419.5276, 595.2756),
            PageFormat::Letter => (612.0, 792.0),
            PageFormat::Legal => (612.0, 1008.0),
            PageFormat::Custom(w, h) => (*w, *h),
        }
    }
}

#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize), serde(rename_all = "snake_case"))]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Orientation {
    #[default]
    Portrait,
    Landscape,
}

#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(deny_unknown_fields, default)
)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Clone, Debug, Default)]
pub struct DocumentMetadata {
    #[cfg_attr(feature = "serde", serde(deserialize_with = "crate::text_value::optional"))]
    pub title: Option<String>,
    #[cfg_attr(feature = "serde", serde(deserialize_with = "crate::text_value::optional"))]
    pub author: Option<String>,
    #[cfg_attr(feature = "serde", serde(deserialize_with = "crate::text_value::optional"))]
    pub subject: Option<String>,
    #[cfg_attr(feature = "serde", serde(deserialize_with = "crate::text_value::optional"))]
    pub keywords: Option<String>,
    #[cfg_attr(feature = "serde", serde(deserialize_with = "crate::text_value::optional"))]
    pub creator: Option<String>,
    pub creation_date: Option<PdfDate>,
    pub mod_date: Option<PdfDate>,
}

/// A UTC timestamp for `/CreationDate`/`/ModDate`. Always an explicit
/// caller-supplied value, never read from the system clock: `wasm32-unknown-unknown`
/// has none, and reproducible output (same `Document` -> byte-identical
/// PDF) is a feature, not an accident.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize), serde(deny_unknown_fields))]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PdfDate {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl PdfDate {
    pub fn new(year: u16, month: u8, day: u8, hour: u8, minute: u8, second: u8) -> Self {
        PdfDate {
            year,
            month,
            day,
            hour,
            minute,
            second,
        }
    }

    /// `D:YYYYMMDDHHmmSSZ` — the PDF date string format (ISO/IEC 32000-1
    /// 7.9.4), UTC only (no offset support needed here).
    pub fn to_pdf_string(self) -> String {
        format!(
            "D:{:04}{:02}{:02}{:02}{:02}{:02}Z",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }

    /// ISO 8601, as XMP (`xmp:CreateDate`/`xmp:ModifyDate`) wants it — the
    /// same fields as `to_pdf_string`, just reordered/repunctuated, not a
    /// second date representation (issue #25).
    pub fn to_xmp_string(self) -> String {
        format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }
}

#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(deny_unknown_fields, default)
)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Margin {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

impl Margin {
    pub fn symmetric(horizontal: f32, vertical: f32) -> Self {
        Margin {
            top: vertical,
            right: horizontal,
            bottom: vertical,
            left: horizontal,
        }
    }

    pub fn all(value: f32) -> Self {
        Margin {
            top: value,
            right: value,
            bottom: value,
            left: value,
        }
    }
}

/// Passed to `Header`/`Footer` closures on every (re-)evaluation. Plain data
/// only, so it can live in `lightweight-pdf-core` without pulling in layout/font
/// knowledge (ADR-010).
#[derive(Clone, Copy, Debug)]
pub struct PageContext {
    pub page: usize,
    pub total_pages: usize,
}

type HeaderFooterFn = Rc<dyn Fn(&PageContext) -> Element>;

/// A header band with a fixed, document-creation-time height (ADR-011): the
/// closure may vary its content per page but never the reserved band size.
#[derive(Clone)]
pub struct Header {
    pub height: f32,
    pub content: HeaderFooterFn,
    /// The element this header was built from (`Header::from_element`, or
    /// a JSON document); `None` for a closure, which JSON cannot hold.
    #[cfg_attr(not(feature = "serde"), allow(dead_code))]
    element: Option<Rc<Element>>,
}

impl Header {
    pub fn new(height: f32, content: impl Fn(&PageContext) -> Element + 'static) -> Self {
        Header {
            height,
            content: Rc::new(content),
            element: None,
        }
    }

    /// A header from a plain element tree: `{page}` and `{total_pages}` in
    /// its texts are replaced on every page (see `fill_placeholders`).
    /// Unlike a closure, it can be written back to JSON.
    pub fn from_element(height: f32, element: Element) -> Self {
        let element = Rc::new(element);
        let template = Rc::clone(&element);
        Header {
            height,
            content: Rc::new(move |ctx| fill_placeholders(&template, ctx)),
            element: Some(element),
        }
    }
}

#[derive(Clone)]
pub struct Footer {
    pub height: f32,
    pub content: HeaderFooterFn,
    /// See `Header::element`.
    #[cfg_attr(not(feature = "serde"), allow(dead_code))]
    element: Option<Rc<Element>>,
}

impl Footer {
    pub fn new(height: f32, content: impl Fn(&PageContext) -> Element + 'static) -> Self {
        Footer {
            height,
            content: Rc::new(content),
            element: None,
        }
    }

    /// See `Header::from_element`.
    pub fn from_element(height: f32, element: Element) -> Self {
        let element = Rc::new(element);
        let template = Rc::clone(&element);
        Footer {
            height,
            content: Rc::new(move |ctx| fill_placeholders(&template, ctx)),
            element: Some(element),
        }
    }
}

/// Copy of `element` with `{page}` and `{total_pages}` replaced by the
/// numbers in `ctx`, in every text it holds: `Text` content and spans,
/// table cells, list items and the children of rows and columns. Any
/// other `{...}` stays as written.
fn fill_placeholders(element: &Element, ctx: &PageContext) -> Element {
    let mut copy = element.clone();
    fill_element(&mut copy, ctx);
    copy
}

fn fill_text(text: &mut String, ctx: &PageContext) {
    if text.contains('{') {
        *text = text
            .replace("{page}", &ctx.page.to_string())
            .replace("{total_pages}", &ctx.total_pages.to_string());
    }
}

fn fill_element(element: &mut Element, ctx: &PageContext) {
    match element {
        Element::Text(t) => {
            fill_text(&mut t.content, ctx);
            for span in t.spans.iter_mut().flat_map(|spans| spans.iter_mut()) {
                fill_text(&mut span.text, ctx);
            }
        }
        Element::Row(r) => r.children.iter_mut().for_each(|c| fill_element(c, ctx)),
        Element::Column(c) => c.children.iter_mut().for_each(|c| fill_element(c, ctx)),
        Element::Table(t) => {
            let cells = t.header.iter_mut().flatten().chain(t.rows.iter_mut().flatten());
            for cell in cells {
                fill_element(&mut cell.element, ctx);
            }
        }
        Element::List(l) => l.items.iter_mut().for_each(|item| fill_element(&mut item.content, ctx)),
        Element::Spacer(_)
        | Element::Line(_)
        | Element::Rect(_)
        | Element::Image(_)
        | Element::Qr(_)
        | Element::TableOfContents(_)
        | Element::PageBreak => {}
    }
}

/// JSON form of a header or footer: a fixed band `height` in points, the
/// `content` element (`{page}` and `{total_pages}` in its texts are
/// replaced on every page) and the first page it is drawn on.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize), serde(deny_unknown_fields))]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Clone, Debug)]
pub struct BandSpec {
    pub height: f32,
    pub content: Element,
    /// First page number (1-based) on which the band is drawn.
    #[cfg_attr(feature = "serde", serde(default = "default_visible_from"))]
    pub visible_from: usize,
}

#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize), serde(deny_unknown_fields))]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[derive(Clone)]
pub struct Document {
    pub page_format: PageFormat,
    #[cfg_attr(feature = "serde", serde(default))]
    pub orientation: Orientation,
    #[cfg_attr(feature = "serde", serde(default))]
    pub margin: Margin,
    /// A closure is not representable in JSON: `Document::to_json` refuses
    /// a `Document` whose header or footer is one, rather than silently
    /// dropping it. A header built with `Header::from_element`, or loaded
    /// from the `header` key of a JSON document, is written back.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub header: Option<Header>,
    #[cfg_attr(feature = "serde", serde(skip))]
    pub footer: Option<Footer>,
    /// JSON form of `header`/`footer`: read by `from_json`, which turns
    /// them into `header`/`footer`, and filled by `to_json`. Always `None`
    /// on a `Document` handed out by this crate.
    #[cfg_attr(feature = "serde", serde(default, rename = "header", skip_serializing_if = "Option::is_none"))]
    #[cfg_attr(not(feature = "serde"), allow(dead_code))]
    pub(crate) header_spec: Option<BandSpec>,
    #[cfg_attr(feature = "serde", serde(default, rename = "footer", skip_serializing_if = "Option::is_none"))]
    #[cfg_attr(not(feature = "serde"), allow(dead_code))]
    pub(crate) footer_spec: Option<BandSpec>,
    #[cfg_attr(feature = "serde", serde(skip, default = "default_visible_from"))]
    pub header_visible_from: usize,
    #[cfg_attr(feature = "serde", serde(skip, default = "default_visible_from"))]
    pub footer_visible_from: usize,
    #[cfg_attr(feature = "serde", serde(default))]
    pub watermark: Option<crate::watermark::Watermark>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub metadata: DocumentMetadata,
    /// `None` (the default) means every element renders exactly as it
    /// always did — `Document::theme(..)` opts in per-document, resolved
    /// once per element as it's `.add()`-ed (see `theme::apply_theme`).
    #[cfg_attr(feature = "serde", serde(default))]
    pub theme: Option<crate::theme::Theme>,
    /// Set by `.pdf_a3b()` (issue #25): asks the facade to write a
    /// PDF/A-3b-conformant document (XMP metadata, `/OutputIntent` with an
    /// embedded sRGB ICC profile, transparency-group colour space) instead
    /// of the default output. Always present on `Document` regardless of
    /// the facade's `pdf-a` Cargo feature (this flag itself costs
    /// nothing) — `render()` returns `RenderError::PdfAFeatureDisabled` if
    /// this is `true` but that feature isn't compiled in, rather than
    /// silently rendering a non-conformant PDF.
    #[cfg_attr(feature = "serde", serde(default))]
    pub pdf_a3b: bool,
    /// Set by `.zugferd_xml(bytes)` (issue #26): the raw bytes of a
    /// caller-supplied ZUGFeRD/Factur-X invoice XML (EN 16931/Comfort
    /// profile) to embed as an associated file. This crate embeds only —
    /// it never generates or validates that XML itself (see ADR-018 in
    /// the local `plan/00-decisions.md`). Not representable in the JSON
    /// schema (same reasoning as `Header`/`Footer`: `to_json()` refuses
    /// outright rather than silently dropping it).
    #[cfg_attr(feature = "serde", serde(skip))]
    pub zugferd_xml: Option<Vec<u8>>,
    /// Set by `.pdf_ua()` (issue #27): asks the facade to write a Tagged
    /// PDF/PDF-UA-conformant document — a structure tree (`/StructTreeRoot`,
    /// one `/StructElem` per heading/paragraph/table/list/figure),
    /// marked content (`BDC`/`EMC` with MCIDs) in every content stream,
    /// and watermark/header/footer content marked as artifacts rather
    /// than structure. Always present regardless of the facade's
    /// `tagged-pdf` Cargo feature (this flag costs nothing) —
    /// `render()` returns `RenderError::TaggedPdfFeatureDisabled` if this
    /// is `true` but that feature isn't compiled in.
    #[cfg_attr(feature = "serde", serde(default))]
    pub pdf_ua: bool,
    /// Document natural language (e.g. `"en-US"`, `"de-DE"`) for the
    /// Catalog's `/Lang` entry — required for PDF/UA, meaningful even
    /// without it (screen readers use `/Lang` to pick a voice/language).
    #[cfg_attr(feature = "serde", serde(default))]
    pub lang: Option<String>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub children: Vec<Element>,
}

#[cfg(feature = "serde")]
fn default_visible_from() -> usize {
    1
}

impl Document {
    pub fn new(page_format: PageFormat) -> Self {
        Document {
            page_format,
            orientation: Orientation::default(),
            margin: Margin::default(),
            header: None,
            footer: None,
            header_spec: None,
            footer_spec: None,
            header_visible_from: 1,
            footer_visible_from: 1,
            watermark: None,
            metadata: DocumentMetadata::default(),
            theme: None,
            pdf_a3b: false,
            zugferd_xml: None,
            pdf_ua: false,
            lang: None,
            children: Vec::new(),
        }
    }

    pub fn theme(mut self, theme: crate::theme::Theme) -> Self {
        self.theme = Some(theme);
        self
    }

    /// Opt in to PDF/A-3b-conformant output (issue #25) — see
    /// `Document::pdf_a3b`'s field doc comment. Needs the facade's `pdf-a`
    /// Cargo feature; without it, `render()` returns
    /// `RenderError::PdfAFeatureDisabled` rather than silently ignoring
    /// this.
    pub fn pdf_a3b(mut self) -> Self {
        self.pdf_a3b = true;
        self
    }

    /// Embeds `xml` as the document's ZUGFeRD/Factur-X invoice data
    /// (EN 16931/Comfort profile, issue #26) — implies `.pdf_a3b()`
    /// (ZUGFeRD/Factur-X *is* a PDF/A-3 file with an embedded invoice,
    /// not an independent opt-in). `xml` must already be a valid EN
    /// 16931 CrossIndustryInvoice document; this crate embeds it
    /// byte-for-byte and never generates or validates the XML itself
    /// (ADR-018).
    pub fn zugferd_xml(mut self, xml: impl Into<Vec<u8>>) -> Self {
        self.pdf_a3b = true;
        self.zugferd_xml = Some(xml.into());
        self
    }

    /// Opt in to Tagged PDF/PDF-UA output (issue #27) — see
    /// `Document::pdf_ua`'s field doc comment. Implies `.pdf_a3b()`: both
    /// need the same XMP/`OutputIntent` machinery, and a combined
    /// PDF/A+PDF/UA document (archival *and* accessible) is what most
    /// real producers of this document class actually want — PDF/UA
    /// without PDF/A isn't a supported combination (ADR-019 in the local
    /// `plan/00-decisions.md`). Needs the facade's `tagged-pdf` Cargo
    /// feature; without it, `render()` returns
    /// `RenderError::TaggedPdfFeatureDisabled`.
    pub fn pdf_ua(mut self) -> Self {
        self.pdf_a3b = true;
        self.pdf_ua = true;
        self
    }

    /// Sets the Catalog's `/Lang` (e.g. `"en-US"`).
    pub fn lang(mut self, lang: impl Into<String>) -> Self {
        self.lang = Some(lang.into());
        self
    }

    /// Effective page dimensions (width, height) in PDF points, accounting for orientation.
    pub fn page_size(&self) -> (f32, f32) {
        let (w, h) = self.page_format.size();
        match self.orientation {
            Orientation::Portrait => (w, h),
            Orientation::Landscape => (h, w),
        }
    }

    pub fn orientation(mut self, orientation: Orientation) -> Self {
        self.orientation = orientation;
        self
    }

    pub fn landscape(mut self) -> Self {
        self.orientation = Orientation::Landscape;
        self
    }

    pub fn portrait(mut self) -> Self {
        self.orientation = Orientation::Portrait;
        self
    }

    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.metadata.title = Some(title.into());
        self
    }

    pub fn author(mut self, author: impl Into<String>) -> Self {
        self.metadata.author = Some(author.into());
        self
    }

    pub fn subject(mut self, subject: impl Into<String>) -> Self {
        self.metadata.subject = Some(subject.into());
        self
    }

    pub fn keywords(mut self, keywords: impl Into<String>) -> Self {
        self.metadata.keywords = Some(keywords.into());
        self
    }

    pub fn creator(mut self, creator: impl Into<String>) -> Self {
        self.metadata.creator = Some(creator.into());
        self
    }

    pub fn creation_date(mut self, date: PdfDate) -> Self {
        self.metadata.creation_date = Some(date);
        self
    }

    pub fn mod_date(mut self, date: PdfDate) -> Self {
        self.metadata.mod_date = Some(date);
        self
    }

    pub fn margin(mut self, margin: Margin) -> Self {
        self.margin = margin;
        self
    }

    pub fn header(mut self, header: Header) -> Self {
        self.header = Some(header);
        self
    }

    pub fn footer(mut self, footer: Footer) -> Self {
        self.footer = Some(footer);
        self
    }

    /// First page number (1-based) on which the header is drawn. Cover-page
    /// convenience, see `plan/02-elementcatalog-and-features.md` ("Deckblatt
    /// / Titelseite").
    pub fn header_visible_from(mut self, page: usize) -> Self {
        self.header_visible_from = page;
        self
    }

    pub fn footer_visible_from(mut self, page: usize) -> Self {
        self.footer_visible_from = page;
        self
    }

    /// Sets a document-wide diagonal stamp ("ENTWURF", "STORNIERT") — an
    /// independent layer, not a normal flow element (Phase 6).
    pub fn watermark(mut self, watermark: crate::watermark::Watermark) -> Self {
        self.watermark = Some(watermark);
        self
    }

    pub fn add(&mut self, element: impl Into<Element>) -> &mut Self {
        let mut element = element.into();
        if let Some(theme) = &self.theme {
            crate::theme::apply_theme(&mut element, theme);
        }
        self.children.push(element);
        self
    }
}

// ---------------------------------------------------------------------
// JSON (issue #17): `Document` ↔ JSON, behind the `serde` feature.
// Header/Footer aren't representable (Rust closures) — excluded from the
// wire format entirely rather than silently dropped; `to_json` refuses
// outright if either is set.
// ---------------------------------------------------------------------

#[cfg(feature = "serde")]
pub const CURRENT_SCHEMA_VERSION: u32 = 1;

/// The versioned envelope every JSON document is wrapped in (ADR-009: an
/// external entry point needs a schema version from day one to stay
/// extensible). Deliberately not `#[serde(flatten)]`ed into `Document` —
/// `flatten` and `deny_unknown_fields` don't compose in serde, and
/// "unknown fields are a clear error, not silent loss" is an explicit
/// acceptance criterion.
#[cfg(feature = "serde")]
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub struct DocumentSchema {
    pub schema_version: u32,
    pub document: Document,
}

#[cfg(feature = "serde")]
#[derive(Debug)]
pub enum DocumentJsonError {
    /// `schema_version` isn't one this version of the crate understands.
    UnsupportedSchemaVersion(u32),
    /// `Document::to_json` on a `Document` whose `header`/`footer` is a
    /// Rust closure — not representable in JSON, so refusing beats
    /// silently dropping it.
    HeaderOrFooterNotSupported,
    /// `Document::to_json` on a `Document` with `zugferd_xml` set (issue
    /// #26) — not representable in JSON either, same reasoning.
    ZugferdXmlNotSupported,
    Json(serde_json::Error),
    /// From `Document::from_template` (issue #18): placeholder/`$each`
    /// resolution against the data tree failed before JSON parsing of
    /// the resolved document even started.
    Template(crate::template::TemplateError),
}

#[cfg(feature = "serde")]
impl std::fmt::Display for DocumentJsonError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DocumentJsonError::UnsupportedSchemaVersion(v) => {
                write!(
                    f,
                    "unsupported schema_version {v} (this crate understands {CURRENT_SCHEMA_VERSION})"
                )
            }
            DocumentJsonError::HeaderOrFooterNotSupported => {
                write!(
                    f,
                    "Document::to_json: a header/footer written as a closure isn't representable in JSON; build it with Header::from_element / Footer::from_element"
                )
            }
            DocumentJsonError::ZugferdXmlNotSupported => {
                write!(
                    f,
                    "Document::to_json: zugferd_xml isn't representable in the JSON schema (issue #26)"
                )
            }
            DocumentJsonError::Json(e) => write!(f, "{e}"),
            DocumentJsonError::Template(e) => write!(f, "{e}"),
        }
    }
}

#[cfg(feature = "serde")]
impl std::error::Error for DocumentJsonError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            DocumentJsonError::Json(e) => Some(e),
            DocumentJsonError::Template(e) => Some(e),
            _ => None,
        }
    }
}

#[cfg(feature = "serde")]
impl Document {
    /// Parses `{"schema_version": N, "document": { .. }}`. Unknown fields
    /// anywhere in the tree are a clear error, never silently dropped. With a
    /// `theme`, every body text that has a `role` takes that role's style.
    pub fn from_json(json: &str) -> Result<Document, DocumentJsonError> {
        let schema: DocumentSchema = serde_json::from_str(json).map_err(DocumentJsonError::Json)?;
        if schema.schema_version != CURRENT_SCHEMA_VERSION {
            return Err(DocumentJsonError::UnsupportedSchemaVersion(schema.schema_version));
        }
        let mut doc = schema.document;
        // The same step `Document::add` does. Header and footer stay out of
        // it, as they do for a `Document` built in Rust.
        if let Some(theme) = &doc.theme {
            for element in &mut doc.children {
                crate::theme::apply_theme(element, theme);
            }
        }
        if let Some(spec) = doc.header_spec.take() {
            doc.header = Some(Header::from_element(spec.height, spec.content));
            doc.header_visible_from = spec.visible_from;
        }
        if let Some(spec) = doc.footer_spec.take() {
            doc.footer = Some(Footer::from_element(spec.height, spec.content));
            doc.footer_visible_from = spec.visible_from;
        }
        Ok(doc)
    }

    /// `crate::template::render_template` + `from_json` in one call — a
    /// template document (with `{{path}}` placeholders and/or `$each`
    /// repetition, see the `template` module) plus a separate data
    /// document, no Rust code needed (issue #18).
    pub fn from_template(
        template_json: &str,
        data_json: &str,
        on_missing: crate::template::MissingPlaceholder,
    ) -> Result<Document, DocumentJsonError> {
        let resolved = crate::template::render_template(template_json, data_json, on_missing).map_err(DocumentJsonError::Template)?;
        Document::from_json(&resolved)
    }

    /// The inverse of `from_json` — round-trips to a byte-identical
    /// rendered PDF. A header or footer written as a Rust closure
    /// (`Header::new`, `Footer::new`) is refused with
    /// `HeaderOrFooterNotSupported`; one from `Header::from_element` or
    /// from JSON is written back.
    pub fn to_json(&self) -> Result<String, DocumentJsonError> {
        if self.zugferd_xml.is_some() {
            return Err(DocumentJsonError::ZugferdXmlNotSupported);
        }
        let mut document = self.clone();
        if let Some(header) = &self.header {
            let element = header.element.as_deref().ok_or(DocumentJsonError::HeaderOrFooterNotSupported)?;
            document.header_spec = Some(BandSpec {
                height: header.height,
                content: element.clone(),
                visible_from: self.header_visible_from,
            });
        }
        if let Some(footer) = &self.footer {
            let element = footer.element.as_deref().ok_or(DocumentJsonError::HeaderOrFooterNotSupported)?;
            document.footer_spec = Some(BandSpec {
                height: footer.height,
                content: element.clone(),
                visible_from: self.footer_visible_from,
            });
        }
        let schema = DocumentSchema {
            schema_version: CURRENT_SCHEMA_VERSION,
            document,
        };
        serde_json::to_string(&schema).map_err(DocumentJsonError::Json)
    }
}

#[cfg(all(test, feature = "serde"))]
mod json_tests {
    use super::*;
    use crate::element::Text;
    use crate::style::{Align, Color};

    fn sample_document() -> Document {
        let mut doc = Document::new(PageFormat::A4).margin(Margin::all(30.0)).title("Rechnung");
        doc.add(Text::new("Hello").size(18.0).color(Color::rgb(200, 0, 0)).align(Align::Center));
        doc
    }

    #[test]
    fn round_trip_preserves_page_format_and_children() {
        let json = sample_document().to_json().expect("to_json should succeed");
        assert!(
            json.contains("\"schema_version\":1"),
            "expected a versioned root field, got: {json}"
        );
        let doc = Document::from_json(&json).expect("from_json should succeed");
        assert_eq!(doc.page_format, PageFormat::A4);
        assert_eq!(doc.metadata.title.as_deref(), Some("Rechnung"));
        assert_eq!(doc.children.len(), 1);
        let Element::Text(t) = &doc.children[0] else {
            panic!("expected a Text child");
        };
        assert_eq!(t.content, "Hello");
        assert_eq!(t.style.size, 18.0);
        assert_eq!(t.style.color, Color::rgb(200, 0, 0));
        assert_eq!(t.style.align, Align::Center);
    }

    #[test]
    fn unknown_field_is_a_clear_error_not_silent_loss() {
        let json = r#"{"schema_version":1,"document":{"page_format":"A4","typo_field":true}}"#;
        let Err(err) = Document::from_json(json) else {
            panic!("an unknown field must be rejected");
        };
        let message = err.to_string();
        assert!(
            message.contains("typo_field") || message.contains("unknown field"),
            "expected the error to mention the unknown field, got: {message}"
        );
    }

    #[test]
    fn from_json_resolves_text_roles_against_the_theme() {
        let mut theme = crate::theme::Theme::default();
        theme.body.size = 40.0;
        theme.heading1.size = 50.0;
        let theme = serde_json::to_string(&theme).unwrap();
        let json = format!(
            r#"{{"schema_version":1,"document":{{"page_format":"A4","theme":{theme},"children":[
                {{"type":"text","content":"a","role":"body"}},
                {{"type":"column","children":[{{"type":"text","content":"b","role":"heading1"}}]}},
                {{"type":"text","content":"c","style":{{"size":9.0}}}}
            ]}}}}"#
        );
        let doc = Document::from_json(&json).expect("themed document should parse");
        let size = |element: &Element| match element {
            Element::Text(t) => t.style.size,
            other => panic!("expected Text, got {other:?}"),
        };
        assert_eq!(size(&doc.children[0]), 40.0);
        let Element::Column(column) = &doc.children[1] else {
            panic!("expected Column");
        };
        assert_eq!(size(&column.children[0]), 50.0);
        assert_eq!(size(&doc.children[2]), 9.0, "text without a role keeps its own style");
    }

    #[test]
    fn whole_placeholders_fill_text_fields_with_any_scalar() {
        let template = r#"{"schema_version":1,"document":{"page_format":"A4","metadata":{"title":"{{nr}}"},"children":[
            {"type":"text","content":"{{nr}}"},
            {"type":"text","content":"{{price}}"},
            {"type":"text","content":"{{paid}}"},
            {"type":"text","content":"","spans":[{"text":"{{nr}}"}]},
            {"type":"text","content":"{{missing}}","url":"{{missing}}"}
        ]}}"#;
        let data = r#"{"nr":2026,"price":12.5,"paid":true}"#;
        let doc = Document::from_template(template, data, crate::template::MissingPlaceholder::Empty).expect("scalars are valid text");
        let texts: Vec<&Text> = doc
            .children
            .iter()
            .map(|e| match e {
                Element::Text(t) => t,
                other => panic!("expected Text, got {other:?}"),
            })
            .collect();
        assert_eq!(doc.metadata.title.as_deref(), Some("2026"));
        assert_eq!(texts[0].content, "2026");
        assert_eq!(texts[1].content, "12.5");
        assert_eq!(texts[2].content, "true");
        assert_eq!(texts[3].spans.as_ref().unwrap()[0].text, "2026");
        assert_eq!((texts[4].content.as_str(), texts[4].url.as_deref()), ("", None));
    }

    #[test]
    fn to_json_refuses_a_document_with_a_header() {
        let mut doc = sample_document();
        doc = doc.header(Header::new(20.0, |_| Element::Text(Text::new("Header"))));
        assert!(matches!(doc.to_json(), Err(DocumentJsonError::HeaderOrFooterNotSupported)));
    }

    #[test]
    fn unsupported_schema_version_is_rejected() {
        let json = r#"{"schema_version":99,"document":{"page_format":"A4"}}"#;
        assert!(matches!(
            Document::from_json(json),
            Err(DocumentJsonError::UnsupportedSchemaVersion(99))
        ));
    }
}
