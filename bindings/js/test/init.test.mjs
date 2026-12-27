import { test } from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { init, LightweightPdf, render } from "../dist/index.js";

const doc = { page_format: "A4", children: [{ type: "text", content: "x" }] };
const envelope = JSON.stringify({ schema_version: 1, document: doc });

// Must stay the first test in this file: only the very first calls of a
// process load the module.
test("concurrent first calls all succeed", async () => {
  const results = await Promise.all([render(doc), render(doc), render(doc)]);
  assert.ok(results.every((bytes) => bytes.length > 0));
});

test("the LightweightPdf class works after init()", async () => {
  await init();
  assert.ok(LightweightPdf.withDefaultFonts().render(envelope).length > 0);
});

test("a renderer without fonts reports an error instead of crashing", async () => {
  await init();
  const renderer = new LightweightPdf();
  assert.throws(() => renderer.measureText("x", "", 100), /no fonts registered/);
  assert.throws(() => renderer.render(envelope), /no fonts registered/);
  const font = await readFile(new URL("../../../assets/fonts/SourceSans3-Regular.ttf", import.meta.url));
  renderer.registerFont("sans-regular", font);
  assert.ok(renderer.render(envelope).length > 0);
});
