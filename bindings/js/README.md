# @casoon/lightweight-pdf

PDF generation from a JSON document (or `{{template}}` + data, see the
main [lightweight-pdf](https://github.com/casoon/lightweight-pdf) repo)
— compiled to WASM from the Rust [`lightweight-pdf`](https://crates.io/crates/lightweight-pdf)
crate. No native dependencies, no headless browser: runs in Node.js and
edge runtimes (Cloudflare Workers, ...).

## Install

```sh
npm install @casoon/lightweight-pdf
```

The WASM module is bundled; nothing else to install.

## Usage

```ts
import { render } from "@casoon/lightweight-pdf";
import { writeFileSync } from "node:fs";

const bytes = await render({
  page_format: "A4",
  children: [
    { type: "text", content: "Invoice #2026-100", style: { size: 20, font: "sans-bold" } },
    {
      type: "table",
      columns: [{ width: { flex: 1 } }, { width: { fixed: 80 }, align: "end" }],
      header: [{ element: { type: "text", content: "Item" } }, { element: { type: "text", content: "Amount" } }],
      rows: [[{ element: { type: "text", content: "Consulting" } }, { element: { type: "text", content: "1,200.00 USD" } }]],
    },
  ],
});

writeFileSync("invoice.pdf", bytes);
```

`Document` (the type used above) is generated from the same JSON Schema
`lwpdf schema` prints — not hand-maintained — so it always matches
exactly what the Rust side accepts. See the main repo's README for the
full element catalog (tables, images, themes, table of contents, ...).

## Templates and diagnostics

```ts
import { renderTemplate, renderWithDiagnostics } from "@casoon/lightweight-pdf";

// {{placeholders}}, $each and $if in a bare document, resolved against data
const pdf = await renderTemplate(template, { customer: "ACME" }, { allowMissing: false });

const { bytes, warnings } = await renderWithDiagnostics(document);
```

## Font registration

```ts
import { init, LightweightPdf } from "@casoon/lightweight-pdf";

await init(); // loads the WASM module; render() and friends do this themselves
const renderer = LightweightPdf.withDefaultFonts(); // bundled Source Sans 3
// or: const renderer = new LightweightPdf(); renderer.registerFont("sans-regular", fontBytes);
// Source Sans 3 Medium is not bundled in this package; register it yourself if needed:
// renderer.registerFont("sans-medium", mediumFontBytes);

```

## Building from source

```sh
npm install
npm run build   # wasm-pack build -> JSON Schema -> generated TypeScript types -> tsc
npm test
```

Requires the Rust toolchain (`wasm32-unknown-unknown` target),
`wasm-pack`, and `wasm-opt` (part of [binaryen](https://github.com/WebAssembly/binaryen)).

## Links

- [Documentation](https://casoon.github.io/lightweight-pdf/)
- [Source and issues](https://github.com/casoon/lightweight-pdf)
- [Rust crate](https://crates.io/crates/lightweight-pdf)

## License

MIT — see [LICENSE](LICENSE).
