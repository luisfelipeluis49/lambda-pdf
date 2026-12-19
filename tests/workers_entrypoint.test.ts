import assert from "node:assert/strict";
import puppeteer, { createPDFStream, init, pdf } from "../workers.ts";

Deno.test("workers entrypoint: init(WebAssembly.Module) renders valid PDFs with zero inline Wasm", async () => {
  const wasmBytes = await Deno.readFile("_wasm/lambda_pdf_wasm.wasm");
  const wasmModule = await WebAssembly.compile(wasmBytes);

  // Idempotent top-level-safe registration
  init(wasmModule);
  init(wasmModule);

  const bytes = await pdf(
    "<h1>Cloudflare Workers PDF</h1><p>Rendered via static WebAssembly.Module.</p>",
    { format: "A4", printBackground: true },
  );
  assert.ok(bytes.byteLength > 1000, "Expected non-trivial PDF output");
  assert.equal(new TextDecoder().decode(bytes.subarray(0, 5)), "%PDF-");

  // Puppeteer drop-in API via workers entrypoint
  const browser = await puppeteer.launch();
  try {
    const page = await browser.newPage();
    await page.setContent("<h2>Workers Page API</h2>");
    const pageBytes = await page.pdf({ format: "Letter" });
    assert.equal(new TextDecoder().decode(pageBytes.subarray(0, 5)), "%PDF-");
  } finally {
    await browser.close();
  }

  // Streaming API via workers entrypoint
  const stream = await createPDFStream("<p>Streamed from edge</p>");
  const chunks: Uint8Array[] = [];
  for await (const chunk of stream) {
    chunks.push(chunk);
  }
  const total = chunks.reduce((acc, c) => acc + c.byteLength, 0);
  assert.ok(total > 500, "Expected streamed PDF bytes");
  assert.equal(new TextDecoder().decode(chunks[0].subarray(0, 5)), "%PDF-");
});

Deno.test("workers entrypoint: init() rejects non-WebAssembly.Module input", () => {
  assert.throws(
    () => {
      init("not-a-module" as unknown as WebAssembly.Module);
    },
    { name: "TypeError", message: /WebAssembly\.Module/ },
  );
});
