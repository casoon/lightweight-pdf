# Changelog

All notable changes to this project are documented in this file. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Versions are the ones published on
crates.io; all workspace crates share one version.

## [Unreleased]

### Added

- **JavaScript:** top-level `renderTemplate()` and `renderWithDiagnostics()` in `@casoon/lightweight-pdf`.
- **Playground:** all four templates are the JSON form of the invoice, offer, report and documentation demos, with letterhead, tables, table of contents, headers and footers.
- **Project page:** a live demo page that runs the browser playground on the site, and an "in use" section pointing to the Solarrechner.
- **JSON:** `header` and `footer` in the document format, with `{page}` and `{total_pages}` in their
  texts, and `Header::from_element` / `Footer::from_element` in Rust. Details:
  [JSON and templates](https://casoon.github.io/lightweight-pdf/docs/guides/json-and-templates/) (#39).
- Table cell vertical alignment (`VerticalAlign::Top`, `Middle`, `Bottom`) on `TableCell`, `TableColumn`, and `Table`, plus `Table::min_row_height` so fixed-size grids can centre their content (#35).
- Source Sans 3 Medium font weight behind optional `default-fonts-medium` feature (#36).
- Measurement API: `measure_text` and `measure_element` in Rust and JavaScript WASM bindings (#37).
- Published Architecture Decision Records (ADR-001 through ADR-019) under `docs/adr/` (#30).
- Prepared `@casoon/lightweight-pdf` npm package version 0.3.0 (#38).

### Changed

- **npm:** the WASM build of `@casoon/lightweight-pdf` now includes the `png` and `pdf-a` features (PNG images and `pdf_a3b` from JSON), about 48 KB gzip larger.
- **crates.io:** the workspace crates are published from the tag workflow (`vX.Y.Z`) via Trusted Publishing, in dependency order, after approval in the `crates-io` environment.
- **Pages:** the project site uses the current shared theme (0.23.2).
- **Project site:** the footer now follows the page language instead of always showing German
  text, and the start page carries a release teaser and an FAQ (theme 0.11.1).
- **Project site:** the start page shows the demo invoice down to its totals, and the demo PDFs in
  `examples/` are regenerated with the current renderer; theme 0.8.3.
- **npm:** `@casoon/lightweight-pdf` 0.3.0 was published once by hand, without provenance; 0.3.1 is the first version published from the tag workflow, and the package now ships its WASM, `LICENSE` and a README with install instructions.
- **npm:** `@casoon/lightweight-pdf` is published from the tag workflow (`npm-vX.Y.Z`) via npm Trusted Publishing — provenance, no stored token — after approval in the `npm` environment.

### Fixed

- **docs.rs:** the crate docs are built with the optional features (`serde`, `schemars`,
  `hyphenation`, `pdf-a`, `zugferd`, `tagged-pdf`, `png`), so their APIs are documented.
- Rich text: the space of every font used in a `Text::rich` span is embedded. Before, a font used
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
