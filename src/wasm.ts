/**
 * Default inline WebAssembly loader for Deno, Node.js 18+, AWS Lambda, and Bun.
 *
 * Registers the self-contained deflate-raw/base64 Wasm bundle on the shared
 * {@link renderPdfWasm} bridge.
 *
 * @module
 */

import { instantiate } from "../_wasm/lambda_pdf_wasm.mjs";
import {
  hasWasmLoader,
  registerWasmLoader,
  renderPdfWasm,
} from "./wasm_bridge.ts";

if (!hasWasmLoader()) {
  registerWasmLoader((forceFresh: boolean) => instantiate(forceFresh));
}

export { renderPdfWasm };
