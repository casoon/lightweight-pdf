// Thin wrapper over the wasm-bindgen bindings (`../pkg`, built by
// `npm run build:wasm`): the Rust side takes a JSON *string* (see
// `lightweight-pdf`'s `wasm_bindings` module doc comment for why), this
// gives callers the `render(document: Document)` object-based API the
// issue describes instead.

import initWasm, { LightweightPdf, RenderResult } from "../pkg/lightweight_pdf.js";
import type { InitInput } from "../pkg/lightweight_pdf.js";
import type { Document, Element, TextStyle } from "./document.js";

export type { Document, Element, TextStyle } from "./document.js";
export { LightweightPdf, RenderResult };

export interface TextMeasurement {
  width: number;
  height: number;
  lines: number;
}

export interface ElementMeasurement {
  width: number;
  height: number;
}

let ready: Promise<unknown> | null = null;
let defaultRenderer: LightweightPdf | null = null;

/**
 * Node has no `fetch` support for `file://` URLs (the `--target web`
 * build's default `init()` loading path), so read the wasm bytes
 * directly there instead. Browsers/bundlers/edge runtimes either
 * polyfill `fetch` for their own asset pipeline or pass their own
 * `wasmInput` to `render`/`getDefaultRenderer` (e.g. a Cloudflare Worker
 * importing the `.wasm` file as an ES module).
 */
async function defaultWasmInput(): Promise<InitInput | undefined> {
  if (typeof process !== "undefined" && process.versions?.node) {
    const { readFile } = await import("node:fs/promises");
    return readFile(new URL("../pkg/lightweight_pdf_bg.wasm", import.meta.url));
  }
  return undefined;
}

/**
 * Loads the wasm module (once). `render()` and the other functions here do
 * this themselves; call it before using the `LightweightPdf` class directly.
 * `wasmInput` is passed straight through to the generated `init()` — omit it
 * to use `defaultWasmInput()`'s Node-vs-fetch detection. A failed load is not
 * remembered, so the next call tries again.
 */
export async function init(wasmInput?: InitInput): Promise<void> {
  // Assigned before anything is awaited: concurrent first calls must share
  // one module instance.
  ready ??= loadWasm(wasmInput).catch((error) => {
    ready = null;
    throw error;
  });
  await ready;
}

async function loadWasm(wasmInput?: InitInput): Promise<void> {
  await initWasm({ module_or_path: wasmInput ?? (await defaultWasmInput()) });
}

/**
 * Loads the wasm module (see `init`) and returns a renderer with the bundled
 * default fonts (Source Sans 3) already registered.
 */
export async function getDefaultRenderer(wasmInput?: InitInput): Promise<LightweightPdf> {
  await init(wasmInput);
  defaultRenderer ??= LightweightPdf.withDefaultFonts();
  return defaultRenderer;
}

/** Renders `document` to a PDF using the bundled default fonts. */
export async function render(document: Document, wasmInput?: InitInput): Promise<Uint8Array> {
  const renderer = await getDefaultRenderer(wasmInput);
  return renderer.render(JSON.stringify({ schema_version: 1, document }));
}

/**
 * Measures `text` with an optional `style` when wrapped against `maxWidth`.
 * If `maxWidth` is omitted, unbounded width is used.
 */
export async function measureText(
  text: string,
  style?: TextStyle,
  maxWidth: number = Infinity,
  wasmInput?: InitInput
): Promise<TextMeasurement> {
  const renderer = await getDefaultRenderer(wasmInput);
  return renderer.measureText(text, style ? JSON.stringify(style) : "", maxWidth);
}

/**
 * Measures an `element` (or subtree) against `maxWidth`.
 * If `maxWidth` is omitted, unbounded width is used.
 */
export async function measure(
  element: Element,
  maxWidth: number = Infinity,
  wasmInput?: InitInput
): Promise<ElementMeasurement> {
  const renderer = await getDefaultRenderer(wasmInput);
  return renderer.measureElement(JSON.stringify(element), maxWidth);
}

export interface RenderWarning {
  page: number;
  kind: string;
  hint: string;
  [key: string]: unknown;
}

export interface RenderDiagnostics {
  bytes: Uint8Array;
  warnings: RenderWarning[];
}

/**
 * Renders a JSON template: `{{placeholders}}`, `$each` and `$if` in `template` (a
 * bare document, as an object or JSON string) are resolved against `data`.
 * A missing placeholder is an error unless `allowMissing` is set, which
 * resolves it to an empty string.
 */
export async function renderTemplate(
  template: unknown,
  data: unknown,
  options: { allowMissing?: boolean } = {},
  wasmInput?: InitInput
): Promise<Uint8Array> {
  const renderer = await getDefaultRenderer(wasmInput);
  return renderer.renderTemplate(
    JSON.stringify({ schema_version: 1, document: typeof template === "string" ? JSON.parse(template) : template }),
    typeof data === "string" ? data : JSON.stringify(data),
    options.allowMissing ?? false
  );
}

/** As `render`, plus the layout warnings (e.g. clipped text) of the run. */
export async function renderWithDiagnostics(document: Document, wasmInput?: InitInput): Promise<RenderDiagnostics> {
  const renderer = await getDefaultRenderer(wasmInput);
  const result = renderer.renderWithDiagnostics(JSON.stringify({ schema_version: 1, document }));
  return { bytes: result.bytes, warnings: result.warnings as RenderWarning[] };
}
