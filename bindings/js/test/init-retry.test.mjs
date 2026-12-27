import { test } from "node:test";
import assert from "node:assert/strict";
import { init, LightweightPdf } from "../dist/index.js";

// In a file of its own: it needs a process in which nothing has loaded the
// module yet.
test("init() can be called again after a failed load", async () => {
  await assert.rejects(() => init(new Uint8Array([1, 2, 3])));
  await init();
  assert.ok(LightweightPdf.withDefaultFonts());
});
