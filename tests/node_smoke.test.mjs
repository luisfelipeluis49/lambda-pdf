import test from "node:test";
import assert from "node:assert/strict";
import { instantiate } from "../_wasm/lambda_pdf_wasm.mjs";

test("Node.js ESM loads gzip-inlined Skia Wasm and renders a valid PDF", async () => {
  const mod = await instantiate();
  const payload = JSON.stringify({
    html:
      "<!doctype html><html><head><title>Node Test</title></head><body><h1>Hello from Node.js Lambda!</h1><p>Rendered via Skia Wasm.</p></body></html>",
    widthPx: 816,
    heightPx: 1056,
    scale: 1,
    marginTopPx: 48,
    marginRightPx: 48,
    marginBottomPx: 48,
    marginLeftPx: 48,
    printBackground: true,
    omitBackground: false,
    preferCssPageSize: false,
    landscape: false,
    hasExplicitSize: true,
    pageRanges: "",
    displayHeaderFooter: false,
    headerTemplate: "",
    footerTemplate: "",
    tagged: true,
    outline: true,
    mediaType: "print",
    mediaFeatures: [],
    viewportWidthPx: 800,
    viewportHeightPx: 600,
    url: "about:blank",
    dateStr: "2026-12-19",
    extraCss: [],
    images: {},
    customFonts: [],
  });

  const encoded = new TextEncoder().encode(payload);
  const reqPtr = mod._lambda_pdf_alloc(encoded.length);
  assert.ok(reqPtr > 0, "Wasm allocation should succeed");

  try {
    mod.HEAPU8.set(encoded, reqPtr);
    const status = mod._lambda_pdf_render(reqPtr, encoded.length);
    if (status !== 0) {
      const errPtr = mod._lambda_pdf_error_ptr();
      const errLen = mod._lambda_pdf_error_len();
      const errMsg = new TextDecoder().decode(
        mod.HEAPU8.subarray(errPtr, errPtr + errLen),
      );
      assert.fail(`Wasm render failed: ${errMsg}`);
    }

    const outPtr = mod._lambda_pdf_result_ptr();
    const outLen = mod._lambda_pdf_result_len();
    assert.ok(outLen > 500, `Expected non-empty PDF, got ${outLen} bytes`);

    const pdfBytes = mod.HEAPU8.slice(outPtr, outPtr + outLen);
    const header = new TextDecoder().decode(pdfBytes.subarray(0, 5));
    assert.equal(header, "%PDF-", "Output must start with %PDF- magic header");
  } finally {
    mod._lambda_pdf_dealloc(reqPtr, encoded.length);
    mod._lambda_pdf_clear();
  }
});
