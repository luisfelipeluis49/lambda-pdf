/**
 * Low-level WebAssembly bridge for invoking the Rust/Skia PDF renderer.
 *
 * Manages lazy singleton instantiation, UTF-8 JSON request marshaling,
 * linear-memory allocation/deallocation, and safe copying of output PDF bytes
 * across potential Wasm memory growth.
 *
 * @module
 */

import {
  instantiate,
  type LambdaPdfWasmModule,
} from "../_wasm/lambda_pdf_wasm.mjs";
import type { NormalizedRenderRequest } from "./types.ts";

const textEncoder = new TextEncoder();
const textDecoder = new TextDecoder("utf-8", { fatal: false });

let cachedModulePromise: Promise<LambdaPdfWasmModule> | null = null;
let needsFreshInstance = false;

function getWasmModule(): Promise<LambdaPdfWasmModule> {
  if (cachedModulePromise === null) {
    const forceFresh = needsFreshInstance;
    needsFreshInstance = false;
    cachedModulePromise = instantiate(forceFresh).catch((err: unknown) => {
      cachedModulePromise = null;
      if (forceFresh) {
        needsFreshInstance = true;
      }
      throw err;
    });
  }
  return cachedModulePromise;
}

/**
 * Renders a normalized PDF request through the inlined WebAssembly Skia engine.
 *
 * All Wasm heap allocations and internal result/error buffers are deterministically
 * freed in a `finally` block so repeated invocations never leak memory.
 *
 * @param request - Fully normalized render payload.
 * @returns Complete PDF document bytes.
 * @throws {Error} If Wasm allocation fails or the renderer returns an error.
 */
export async function renderPdfWasm(
  request: NormalizedRenderRequest,
): Promise<Uint8Array> {
  const mod = await getWasmModule();
  const reqBytes = textEncoder.encode(JSON.stringify(request));
  const reqLen = reqBytes.byteLength;

  let reqPtr = 0;
  try {
    reqPtr = mod._lambda_pdf_alloc(reqLen);
    if (reqPtr === 0 && reqLen > 0) {
      throw new Error(
        `Failed to allocate ${reqLen} bytes in WebAssembly linear memory.`,
      );
    }

    // Access HEAPU8 fresh after _lambda_pdf_alloc in case memory grew.
    if (reqLen > 0) {
      mod.HEAPU8.set(reqBytes, reqPtr);
    }

    const status = mod._lambda_pdf_render(reqPtr, reqLen);

    // CRITICAL: Re-read mod.HEAPU8 AFTER _lambda_pdf_render because Wasm
    // memory growth detaches any previously cached ArrayBuffer views.
    if (status !== 0) {
      const errPtr = mod._lambda_pdf_error_ptr();
      const errLen = mod._lambda_pdf_error_len();
      let message = `PDF rendering failed with Wasm error code ${status}.`;
      if (errPtr !== 0 && errLen > 0) {
        const errSlice = mod.HEAPU8.slice(errPtr, errPtr + errLen);
        const decoded = textDecoder.decode(errSlice).trim();
        if (decoded.length > 0) {
          message = decoded;
        }
      }
      throw new Error(message);
    }

    const outPtr = mod._lambda_pdf_result_ptr();
    const outLen = mod._lambda_pdf_result_len();
    if (outPtr === 0 || outLen === 0) {
      return new Uint8Array(0);
    }

    // Copy output bytes out of Wasm memory before _lambda_pdf_clear() frees them.
    return mod.HEAPU8.slice(outPtr, outPtr + outLen);
  } catch (err: unknown) {
    // If a Wasm trap/abort occurs, reset the cached instance so subsequent
    // Lambda warm invocations can recover cleanly with a fresh Wasm instance.
    if (err instanceof WebAssembly.RuntimeError) {
      cachedModulePromise = null;
      needsFreshInstance = true;
    }
    throw err;
  } finally {
    if (cachedModulePromise !== null) {
      if (reqPtr !== 0) {
        mod._lambda_pdf_dealloc(reqPtr, reqLen);
      }
      mod._lambda_pdf_clear();
    }
  }
}
