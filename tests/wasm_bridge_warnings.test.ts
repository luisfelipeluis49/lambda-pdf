import assert from "node:assert/strict";
import { pdf, PDFMemoryLimitError, type RenderWarning } from "../mod.ts";
import { registerWasmLoader } from "../src/wasm_bridge.ts";

const PDF_BYTES = new TextEncoder().encode("%PDF-stub");
const ENGINE_WARNING = { code: "missing_glyph", message: "U+2713" };

/** Minimal engine: a fixed heap with the PDF at 8 and the warnings at 64. */
function stubEngine(
  warningJson: string | null,
  status = 0,
  onRender?: (engine: object) => void,
) {
  const calls: string[] = [];
  const heap = new Uint8Array(1 << 20);
  const warning = new TextEncoder().encode(warningJson ?? "");
  heap.set(PDF_BYTES, 8);
  heap.set(warning, 64);
  const engine = {
    HEAPU8: heap,
    _lambda_pdf_alloc: () => 4096,
    _lambda_pdf_dealloc: () => {},
    _lambda_pdf_render: () => {
      onRender?.(engine);
      return status;
    },
    _lambda_pdf_result_ptr: () => 8,
    _lambda_pdf_result_len: () => PDF_BYTES.length,
    _lambda_pdf_error_ptr: () => 8,
    _lambda_pdf_error_len: () => PDF_BYTES.length,
    _lambda_pdf_clear: () => {
      calls.push("clear");
    },
    ...(warningJson === null ? {} : {
      _lambda_pdf_warnings_ptr: () => 64,
      _lambda_pdf_warnings_len: () => warning.length,
    }),
  };
  registerWasmLoader(() => Promise.resolve(engine));
  return calls;
}

async function render(calls: string[]): Promise<RenderWarning[]> {
  const warnings: RenderWarning[] = [];
  const bytes = await pdf("<p>x</p>", {
    onWarning: (w) => {
      calls.push("warn");
      warnings.push(w);
    },
  });
  assert.deepEqual(bytes, PDF_BYTES);
  return warnings;
}

Deno.test("bridge: an engine without the warning exports still renders", async () => {
  assert.deepEqual(await render(stubEngine(null)), []);
});

Deno.test("bridge: engine warnings arrive after the buffers are released", async () => {
  const calls = stubEngine(JSON.stringify([ENGINE_WARNING]));
  assert.deepEqual(await render(calls), [ENGINE_WARNING]);
  assert.deepEqual(calls, ["clear", "warn"]);
});

Deno.test("bridge: malformed or unknown engine warnings are ignored", async () => {
  for (const json of ["", "{", "null", '[null,1,{"code":"other"}]']) {
    assert.deepEqual(await render(stubEngine(json)), []);
  }
});

Deno.test("bridge: a failed render reports no engine warnings", async () => {
  const calls = stubEngine(JSON.stringify([ENGINE_WARNING]), 1);
  await assert.rejects(render(calls), /%PDF-stub/);
  assert.deepEqual(calls, ["clear"]);
});

Deno.test("bridge: a render that was denied memory fails even when it reports success", async () => {
  // Skia can carry on after a failed allocation and leave content out.
  const calls = stubEngine(
    null,
    0,
    (engine) => Object.assign(engine, { memoryDenied: true }),
  );
  await assert.rejects(render(calls), PDFMemoryLimitError);
  assert.deepEqual(calls, [], "the broken instance is dropped, not cleaned");
});
