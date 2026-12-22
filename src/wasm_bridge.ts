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
import type {
  NormalizedRenderRequest,
  RenderWarning,
  RenderWarningCallback,
  RenderWarningCode,
} from "./types.ts";

/**
 * Factory function that returns an instantiated {@link LambdaPdfWasmModule}.
 */
export type WasmModuleLoader = (
  forceFresh: boolean,
) => Promise<LambdaPdfWasmModule>;

/**
 * Optional native PDF renderer callback (for example, backed by a Node.js
 * N-API or FFI addon compiled from `native/`).
 *
 * Receives the JSON-serialized render request and returns complete PDF bytes.
 * Only the bytes cross this hook, so engine warnings such as `"missing_glyph"`
 * are not reported for renders made by a native renderer.
 */
export type NativePdfRenderer = (
  requestJson: string,
) => Uint8Array | Promise<Uint8Array>;

/**
 * Engine module whose warning exports may be absent: callers can supply their
 * own (older) `.wasm` build.
 */
type WarningCapableModule = LambdaPdfWasmModule & {
  _lambda_pdf_warnings_ptr?(): number;
  _lambda_pdf_warnings_len?(): number;
  /** Read by the runtime glue when the engine asks for more memory. */
  maxMemoryBytes?: number;
  /** Set by the runtime glue when it could not give the engine more memory. */
  memoryDenied?: boolean;
};

/**
 * Thrown when a document needs more memory than `PDFOptions.maxMemoryBytes`
 * allows, or than the platform gives the WebAssembly engine.
 *
 * Catch it to answer "document too large". The next render starts with a fresh
 * engine instance, so the error does not affect other documents.
 */
export class PDFMemoryLimitError extends Error {
  /** The `maxMemoryBytes` of the render, or `undefined` when none was set. */
  readonly maxMemoryBytes?: number;

  /** Creates the error for a render with the given limit, if it had one. */
  constructor(maxMemoryBytes?: number) {
    super(
      maxMemoryBytes === undefined
        ? "The document is too large: the PDF engine could not get more memory."
        : `The document is too large: rendering it needs more than maxMemoryBytes (${maxMemoryBytes}).`,
    );
    this.name = "PDFMemoryLimitError";
    this.maxMemoryBytes = maxMemoryBytes;
  }
}

const ENGINE_WARNING_CODES: readonly RenderWarningCode[] = [
  "missing_glyph",
  "table_overflow",
];

const textEncoder = new TextEncoder();
const textDecoder = new TextDecoder("utf-8", { fatal: false });

let activeLoader: WasmModuleLoader | null = null;
let cachedModulePromise: Promise<LambdaPdfWasmModule> | null = null;
let cachedModule: LambdaPdfWasmModule | null = null;
let needsFreshInstance = false;
let activeNativeRenderer: NativePdfRenderer | null = null;

/**
 * Registers the active Wasm module loader and resets any cached instance.
 */
export function registerWasmLoader(loader: WasmModuleLoader): void {
  activeLoader = loader;
  cachedModulePromise = null;
  cachedModule = null;
  needsFreshInstance = false;
}

/**
 * Returns whether a Wasm loader has been registered.
 */
export function hasWasmLoader(): boolean {
  return activeLoader !== null;
}

/**
 * Registers an optional native PDF renderer that bypasses the WebAssembly
 * boundary when invoked from `pdf()` or `Page.pdf()`.
 *
 * Pass `null` to unregister the native renderer and revert to the WebAssembly
 * engine.
 */
export function registerNativeRenderer(
  renderer: NativePdfRenderer | null,
): void {
  activeNativeRenderer = renderer;
}

/**
 * Returns whether an optional native PDF renderer is currently registered.
 */
export function hasNativeRenderer(): boolean {
  return activeNativeRenderer !== null;
}

function isNativeLoadOrInitError(err: unknown): boolean {
  if (!(err instanceof Error)) {
    return false;
  }
  const code = (err as { code?: unknown }).code;
  if (
    code === "ERR_DLOPEN_FAILED" ||
    code === "MODULE_NOT_FOUND" ||
    code === "ERR_MODULE_NOT_FOUND" ||
    code === "ENOENT"
  ) {
    return true;
  }
  return /\b(?:dlopen|load|init|initialize|initialise|unavailable|not found|not supported|unsupported)\b/i
    .test(err.message);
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
    const promise = activeLoader(forceFresh).then((mod) => {
      if (cachedModulePromise === promise) {
        cachedModule = mod;
      }
      return mod;
    }, (err: unknown) => {
      if (cachedModulePromise === promise) {
        cachedModulePromise = null;
      }
      throw err;
    });
    cachedModulePromise = promise;
  }
  return cachedModulePromise;
}

/**
 * Makes the next render start with a fresh instance. Does nothing when another
 * render has already replaced `mod`.
 */
function discardWasmModule(mod: LambdaPdfWasmModule): void {
  if (cachedModule === mod) {
    cachedModulePromise = null;
    cachedModule = null;
    needsFreshInstance = true;
  }
}

/** The glue changes this during a call into the engine, which the type checker cannot see. */
function wasMemoryDenied(mod: WarningCapableModule): boolean {
  return mod.memoryDenied === true;
}

/**
 * Copies the warnings of the last render out of Wasm memory. Diagnostics never
 * fail a render, so an engine without them or malformed data yields none.
 */
function readEngineWarnings(mod: WarningCapableModule): RenderWarning[] {
  if (
    typeof mod._lambda_pdf_warnings_ptr !== "function" ||
    typeof mod._lambda_pdf_warnings_len !== "function"
  ) {
    return [];
  }
  const ptr = mod._lambda_pdf_warnings_ptr();
  const len = mod._lambda_pdf_warnings_len();
  if (ptr === 0 || len === 0) {
    return [];
  }
  let parsed: unknown;
  try {
    parsed = JSON.parse(textDecoder.decode(mod.HEAPU8.slice(ptr, ptr + len)));
  } catch {
    return [];
  }
  const warnings: RenderWarning[] = [];
  for (const item of Array.isArray(parsed) ? parsed : []) {
    if (
      ENGINE_WARNING_CODES.includes(item?.code) &&
      typeof item.message === "string"
    ) {
      warnings.push({ code: item.code, message: item.message });
    }
  }
  return warnings;
}

/**
 * Renders a normalized PDF request through the active WebAssembly Skia engine.
 *
 * All Wasm heap allocations and internal result/error buffers are deterministically
 * freed in a `finally` block so repeated invocations never leak memory.
 *
 * @param request - Fully normalized render payload.
 * @param onWarning - Receives engine warnings after a successful render, once
 * the engine buffers are released.
 * @param maxMemoryBytes - Limit for the engine's memory, if any.
 * @returns Complete PDF document bytes.
 * @throws {PDFMemoryLimitError} If the engine cannot get the memory it needs.
 * @throws {Error} If the renderer returns an error.
 */
export async function renderPdfWasm(
  request: NormalizedRenderRequest,
  onWarning?: RenderWarningCallback,
  maxMemoryBytes?: number,
): Promise<Uint8Array> {
  const requestJson = JSON.stringify(request);

  if (activeNativeRenderer !== null) {
    const nativeRenderer = activeNativeRenderer;
    try {
      const result = await nativeRenderer(requestJson);
      if (!(result instanceof Uint8Array)) {
        throw new TypeError("Native PDF renderer must return a Uint8Array.");
      }
      return result;
    } catch (err: unknown) {
      if (!(isNativeLoadOrInitError(err) && activeLoader !== null)) {
        throw err;
      }
      // Native addon failed to load/initialize; seamlessly fall back to Wasm.
    }
  }

  let mod: WarningCapableModule = await getWasmModule();
  if (maxMemoryBytes !== undefined && mod.HEAPU8.byteLength > maxMemoryBytes) {
    // Memory never shrinks, so an earlier and larger document left too much of it.
    discardWasmModule(mod);
    mod = await getWasmModule();
    if (mod.HEAPU8.byteLength > maxMemoryBytes) {
      throw new PDFMemoryLimitError(maxMemoryBytes);
    }
  }
  mod.maxMemoryBytes = maxMemoryBytes;
  mod.memoryDenied = false;
  const reqBytes = textEncoder.encode(requestJson);
  const reqLen = reqBytes.byteLength;
  let reqPtr = 0;
  let pdfBytes: Uint8Array;
  let warnings: RenderWarning[] = [];
  let usable = true;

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
    if (wasMemoryDenied(mod)) {
      // Skia can carry on after a failed allocation and leave content out.
      throw new PDFMemoryLimitError(maxMemoryBytes);
    }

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
    // Copy output bytes out of Wasm memory before _lambda_pdf_clear() frees them.
    pdfBytes = outPtr === 0 || outLen === 0
      ? new Uint8Array(0)
      : mod.HEAPU8.slice(outPtr, outPtr + outLen);
    if (onWarning) {
      warnings = readEngineWarnings(mod);
    }
  } catch (err: unknown) {
    // If a Wasm trap/abort occurs, reset the cached instance so subsequent
    // warm invocations recover cleanly with a fresh Wasm instance. A RangeError is
    // the host's own call stack limit, which also abandons the render midway.
    const outOfMemory = wasMemoryDenied(mod);
    if (
      outOfMemory || err instanceof WebAssembly.RuntimeError ||
      err instanceof RangeError
    ) {
      usable = false;
      discardWasmModule(mod);
    }
    throw outOfMemory ? new PDFMemoryLimitError(maxMemoryBytes) : err;
  } finally {
    if (usable) {
      if (reqPtr !== 0) {
        mod._lambda_pdf_dealloc(reqPtr, reqLen);
      }
      mod._lambda_pdf_clear();
    }
  }

  for (const warning of warnings) {
    onWarning?.(warning);
  }
  return pdfBytes;
}
