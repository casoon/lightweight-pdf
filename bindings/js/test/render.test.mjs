import { test } from "node:test";
import assert from "node:assert/strict";
import { render, renderTemplate, renderWithDiagnostics } from "../dist/index.js";

test("render() produces a valid PDF from a plain object document", async () => {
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

  assert.ok(bytes instanceof Uint8Array, "expected a Uint8Array");
  assert.ok(bytes.length > 0, "expected a non-empty result");
  const header = Buffer.from(bytes.subarray(0, 5)).toString("ascii");
  assert.equal(header, "%PDF-", "expected a PDF header");
});

test("render() accepts JSON header and footer bands", async () => {
  const doc = (extra) => ({
    page_format: "A4",
    children: [{ type: "text", content: "Body" }],
    ...extra,
  });
  const band = (text) => ({ height: 20, content: { type: "text", content: text } });
  const plain = await render(doc({}));
  const banded = await render(doc({ header: band("Header"), footer: band("Footer") }));
  assert.equal(Buffer.from(banded.subarray(0, 5)).toString("ascii"), "%PDF-");
  assert.notEqual(banded.length, plain.length, "bands should change the output");
});

test("renderTemplate() resolves placeholders and errors on missing ones", async () => {
  const template = { page_format: "A4", children: [{ type: "text", content: "Hello {{name}}" }] };
  const bytes = await renderTemplate(template, { name: "World" });
  assert.equal(Buffer.from(bytes.subarray(0, 5)).toString("ascii"), "%PDF-");
  await assert.rejects(() => renderTemplate(template, {}));
  const lenient = await renderTemplate(template, {}, { allowMissing: true });
  assert.ok(lenient.length > 0);
});

test("renderWithDiagnostics() returns bytes and a warnings array", async () => {
  const { bytes, warnings } = await renderWithDiagnostics({
    page_format: "A4",
    children: [{ type: "text", content: "Body" }],
  });
  assert.equal(Buffer.from(bytes.subarray(0, 5)).toString("ascii"), "%PDF-");
  assert.ok(Array.isArray(warnings));
});

test("render() writes PDF/A-3b when pdf_a3b is set", async () => {
  const bytes = await render({
    page_format: "A4",
    pdf_a3b: true,
    children: [{ type: "text", content: "Archive" }],
  });
  const text = Buffer.from(bytes).toString("latin1");
  assert.ok(text.includes("OutputIntent"), "expected an /OutputIntent entry");
});
