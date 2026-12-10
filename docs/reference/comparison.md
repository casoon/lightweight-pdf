---
title: Comparison
description: How lightweight-pdf compares with printpdf, genpdf, Typst, krilla/pdf-writer and browser-based PDF generation.
order: 3
---

Checked against each project's own README and crates.io page in December 2026, not from memory.
Dates and versions are as of then. Numbers that are not published anywhere are marked as such
rather than guessed.

| | Layout and pagination | WASM | WASM/binary size | Dependencies | Fonts/subsetting | Images | Licence | Maintenance |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| **lightweight-pdf** | Own layout primitives (tables with vertical alignment, headers and footers with page numbers, table of contents), automatic page-count-stable pagination (two-pass), `measure` API for text and elements, JSON templates (with `$each` and `$if`), QR codes as vector paths | First-class target, tested in CI; published to npm as `@casoon/lightweight-pdf` | ~1.3 MiB / ~645 KiB gzip for the npm package module (`png` and `pdf-a` included, measured with peakmark) | 1 required (`skrifa`); no `image`/GUI/shaping stack | Own TrueType subsetter, only used glyphs embedded | JPEG passthrough, PNG decode and re-embed (feature-gated); PDF/A-3b, PDF/UA-1 and ZUGFeRD output (feature-gated) | MIT | Active – v0.6.0 |
| [printpdf](https://github.com/fschutt/printpdf) | HTML-to-PDF layout (`html` feature, on by default) with tables, page breaks and footnotes, which the README calls still evolving; manual positioning with ops otherwise | Yes, described as a Rust/WASM library, with a WASM demo linked from the README | Not measured/published | 15 required deps; the default `html` feature adds the `azul-*` layout engine, `xmlparser` and `rust-fontconfig`; `image` is optional | Shaping via `allsorts` (`allsorts-azul` dependency); subsetting on save | Via the optional `image` feature | MIT (bundled fonts BSD-3-Clause) | Active – v0.13.1, published 2026-12-03 |
| [genpdf](https://git.sr.ht/~ireas/genpdf-rs) | Layout on top of an old printpdf + rusttype pairing | Not documented | Not measured/published | printpdf/rusttype pairing from 2021 | Via rusttype | Via printpdf | Apache-2.0 OR MIT | No release since v0.2.0, published 2021-06-17 |
| [Typst](https://github.com/typst/typst) | Full typesetting system with its own markup language, not a document-tree API | The compiler is available as WASM through the third-party typst.ts; not built primarily as an embeddable "call a function, get PDF bytes" library | Not published | Full compiler, available as the `typst` crate | Full shaping and subsetting | Full raster/vector | Apache-2.0 | Active – typst v0.15.1, published 2026-07-17 |
| [krilla](https://github.com/LaurenzV/krilla) / [pdf-writer](https://github.com/typst/pdf-writer) | None – krilla lists text layout, tables, page breaking and headers/footers as out of scope; pdf-writer is lower-level still | Not documented (pure Rust, plausible) | Not measured/published | 14 required deps (krilla), optional ones for images, text shaping and `pdf` | Shaping via optional `rustybuzz` (`simple-text`, default), `skrifa`; subsetting for CFF and TrueType | Full raster/vector | MIT OR Apache-2.0 | Active – krilla v0.8.2, published 2026-06-04 |
| Headless Chrome / wkhtmltopdf | Full HTML/CSS layout via a browser engine | No – needs a native browser binary | Chromium alone is hundreds of MiB | A whole browser | Whatever the OS/browser provides | Full | Chromium: BSD-style; wkhtmltopdf: LGPLv3 | Headless Chrome: active; wkhtmltopdf: [archived since January 2023](https://github.com/wkhtmltopdf/wkhtmltopdf) |

The size figure for lightweight-pdf is the accepted peakmark baseline (`peakmark.baseline.json`: 1357422 B raw,
650684 B gzip), see [WASM and JavaScript](../../guides/wasm/).

## Where lightweight-pdf is behind

- **Conformance levels.** krilla supports Tagged PDF/PDF-UA and PDF/A-1, -2, -3 and -4.
  lightweight-pdf covers PDF/A-3b and PDF/UA-1 (with ZUGFeRD embedding on top) since 0.3.0, and
  nothing else.
- **Input richness.** Every HTML-based approach, and Typst's own language, accepts far richer input
  than this project's fixed builder/JSON document tree. There is no way to hand it arbitrary
  HTML/CSS or a typesetting language. That boundary is deliberate, but it is a real limitation if
  that is what you need.
- **Text shaping.** There is no font-shaping stack, unlike printpdf (`allsorts`), Typst or krilla
  (`rustybuzz`).
