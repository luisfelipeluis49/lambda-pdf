/**
 * Decoupled WebAssembly rendering bridge shared by both the default inline
 * runtime (`mod.ts`) and the lightweight Cloudflare Workers / edge runtime
 * (`workers.ts`).
 *
 * Intentionally has ZERO static imports of `_wasm/lambda_pdf_wasm.mjs` so edge
 * bundlers (Wrangler / esbuild) tree-shake away the inline base64 Wasm bundle
 * when importing `@pdfs/lambda-pdf/workers`.
 *
 * @module
 */

import type { LambdaPdfWasmModule } from "../_wasm/lambda_pdf_wasm.d.ts";
import type { NormalizedRenderRequest } from "./types.ts";

/**
 * Factory function that returns an instantiated {@link LambdaPdfWasmModule}.
 */
export type WasmModuleLoader = (
  forceFresh: boolean,
) => Promise<LambdaPdfWasmModule>;

const textEncoder = new TextEncoder();
const textDecoder = new TextDecoder("utf-8", { fatal: false });

let activeLoader: WasmModuleLoader | null = null;
let cachedModulePromise: Promise<LambdaPdfWasmModule> | null = null;
let needsFreshInstance = false;

/**
 * Registers the active Wasm module loader and resets any cached instance.
 */
export function registerWasmLoader(loader: WasmModuleLoader): void {
  activeLoader = loader;
  cachedModulePromise = null;
  needsFreshInstance = false;
}

/**
 * Returns whether a Wasm loader has been registered.
 */
export function hasWasmLoader(): boolean {
  return activeLoader !== null;
}

function getWasmModule(): Promise<LambdaPdfWasmModule> {
  if (activeLoader === null) {
    return Promise.reject(
      new Error(
        'WebAssembly engine is not initialized. On Cloudflare Workers, call init(wasmModule) from "@pdfs/lambda-pdf/workers" with your statically imported .wasm module before calling pdf().',
      ),
    );
  }
  if (cachedModulePromise === null) {
    const forceFresh = needsFreshInstance;
    needsFreshInstance = false;
    cachedModulePromise = activeLoader(forceFresh).catch((err: unknown) => {
      cachedModulePromise = null;
      throw err;
    });
  }
  return cachedModulePromise;
}

/**
 * Renders a normalized PDF request through the active WebAssembly Skia engine.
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
    // warm invocations recover cleanly with a fresh Wasm instance.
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
