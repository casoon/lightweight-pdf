# Changelog

All notable changes to this project are documented in this file. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Versions are the ones published on
crates.io; all workspace crates share one version.

## [Unreleased]

### Changed

- **Project site:** the start page and the package links mention the npm package `@casoon/lightweight-pdf` and the `$if` template directive.
- **Pages:** the project site uses the current shared theme (0.27.0).
- **Pages:** the footer links the matching CASOON service page.

## [0.6.0] - 2026-12-10

### Changed

- **Contributors:** crates.io and npm are published by one release workflow (`release.yml`) from a single `vX.Y.Z` tag with one approval in the `release` environment; the `npm-v*` tag is gone.

## [0.5.0] - 2026-12-09

### Added

- **Elements:** `Qr` (`{"type": "qr", "data": ...}` in JSON) draws a QR code as vector paths, with error-correction level (`ecc`), quiet zone, colours and alt text. It adds the pure-Rust `qrcodegen` crate, about 8 KB gzip to the WASM module. Details:
  [Layout](https://casoon.github.io/lightweight-pdf/docs/guides/layout/).
- **Templates:** `{"$if": "path", "then": ..., "else": ...}` includes or omits array elements depending on whether a data value is truthy; a missing path counts as false. Details: [JSON and templates](https://casoon.github.io/lightweight-pdf/docs/guides/json-and-templates/).

### Changed

- **Docs:** the comparison page is re-checked against the other projects' current READMEs and crates.io pages (versions, dependency counts, features) and shows the 0.6.0 feature set and package size.

## [0.4.0] - 2026-12-07

### Added

- **JSON:** `header` and `footer` in the document format, with `{page}` and `{total_pages}` in their
  texts, and `Header::from_element` / `Footer::from_element` in Rust. Details:
  [JSON and templates](https://casoon.github.io/lightweight-pdf/docs/guides/json-and-templates/) (#39).
- **JavaScript:** top-level `renderTemplate()` and `renderWithDiagnostics()` in `@casoon/lightweight-pdf`.
- **JavaScript and Rust:** `measure_text` and `measure_element` (`measureText`, `measure`) to measure text and elements before layout (#37).
- **Tables:** vertical alignment (`VerticalAlign::Top`, `Middle`, `Bottom`) on `TableCell`, `TableColumn` and `Table`, plus `Table::min_row_height` so fixed-size grids can centre their content (#35).
- **Fonts:** Source Sans 3 Medium behind the optional `default-fonts-medium` feature (#36).
- **Playground:** all four templates are the JSON form of the invoice, offer, report and documentation demos, with letterhead, tables, table of contents, headers and footers.
- **Project page:** a live demo page that runs the browser playground on the site, and an "in use" section pointing to the Solarrechner.
- **Docs:** the architecture decision records are published under `docs/adr/` (#30), and the README shows a recorded terminal demo (#45).

### Changed

- **npm:** the WASM build of `@casoon/lightweight-pdf` now includes the `png` and `pdf-a` features (PNG images and `pdf_a3b` from JSON), about 48 KB gzip larger.
- **npm:** `@casoon/lightweight-pdf` is published from the tag workflow (`npm-vX.Y.Z`) via npm Trusted Publishing, with provenance and no stored token, after approval in the `npm` environment. 0.3.0 was published once by hand without provenance; 0.3.1 is the first version from the workflow and ships its WASM, `LICENSE` and a README with install instructions.
- **crates.io:** the workspace crates are published from the tag workflow (`vX.Y.Z`) via Trusted Publishing, in dependency order, after approval in the `crates-io` environment.
- **Project site:** current shared theme (0.23.2); the footer follows the page language, the start page carries a release teaser and an FAQ, and shows the demo invoice down to its totals. The demo PDFs in `examples/` are regenerated with the current renderer.
- **Contributors:** CI gates the WASM size and memory of `lightweight-pdf` and the npm package module with peakmark.

### Fixed

- **docs.rs:** the crate docs are built with the optional features (`serde`, `schemars`,
  `hyphenation`, `zugferd`, `tagged-pdf`, `png`), so their APIs are documented.
- **Rich text:** the space of every font used in a `Text::rich` span is embedded. Before, a font used
  only in rich text (e.g. an italic span) lacked it, so the gaps before its words came out too
  wide and lines ran past their box.

## [0.3.0] - 2026-09-01

### Added

- PDF/A-3b output with `Document::pdf_a3b()` (`pdf-a` feature), verified with veraPDF (#25).
- ZUGFeRD/Factur-X invoice XML embedding with `Document::zugferd_xml()` (`zugferd` feature),
  verified with veraPDF and Mustang (#26).
- Tagged PDF/PDF-UA-1 output with `Document::pdf_ua()` (`tagged-pdf` feature), verified with
  veraPDF (#27).
- `lwpdf` command-line tool: `render`, `validate`, `fonts` and `schema` (#19).
- Data-driven JSON templates with `{{placeholders}}` and `$each` (#18).
- JSON (de)serialisation of documents (`serde` feature) (#17).
- wasm-bindgen bindings and the `@casoon/lightweight-pdf` package sources in `bindings/js` (#22).
- Cloudflare Worker starter with measured size and timings (#23) and a browser playground (#24).
- `lightweight-pdf-testing`: pixel-diff snapshot testing for PDFs (#21).
- `TableOfContents`, filled from the document's headings (#10).
- Soft hyphens and automatic hyphenation (`hyphenation` feature) (#13).
- `Text::rich()` with inline spans (#11).
- `Document::theme()` with named style roles (#16).
- Per-cell table styling (#15), table `rowspan` (#14) and `Table::from_rows()` (#20).
- PDF bookmarks from the heading hierarchy (#9) and internal links with `Text::anchor()` and
  `.link_to()` (#8).
- `Align::Justify` for text (#12).
- Complete `/Info` metadata with creation and modification date, `/Producer` and a deterministic
  `/ID` (#3).
- Flate compression of content streams, font programs and image samples (`compress` feature, on
  by default) (#2).
- CI tracks WASM size and fails on an unannounced gzip size regression (#31).

### Changed

- A missing font variant is a typed error, `RenderError::MissingFont`, instead of a silent
  fallback (#5).
- Missing glyphs are reported as a layout warning instead of being dropped silently (#6).

### Fixed

- Non-deterministic PDF output when a document used several font weights.
- A panic when rendering with an empty font registry.

## [0.2.1] - 2026-08-24

### Added

- Page formats A3, A5, Letter, Legal and custom sizes, plus landscape and portrait orientation.
- PDF document metadata.
- Hyperlinks on text.
- Rounded and dashed borders.
- Table `colspan`.
- Italic font keys.

## [0.2.0] - 2026-08-22

### Breaking

- `lightweight-pdf-writer`: `PdfImage` renamed to `ImageXObject` and its `data` field to `bytes`;
  `ContentBuilder::text_rotated` takes a `TextRotation`; `PdfWriter::finish` is no longer public.

### Fixed

- A composite glyph with an invalid glyph ID could panic on malformed fonts.
- Missing overflow check on PNG dimensions.

## [0.1.0] - 2026-08-21

### Added

- First release: builder API over layout primitives, automatic pagination, own PDF writer and
  TrueType subsetter (`skrifa` for parsing), bundled Source Sans 3 fonts and a custom font
  registry (#1).
