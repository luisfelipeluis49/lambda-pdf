/**
 * Optional Node.js ESM loader helper for `@pdfs/lambda-pdf-native` (or a local
 * N-API / native addon exposing `renderPdfFromJson(requestJson: string): Uint8Array`).
 *
 * Gracefully returns `null` when no native addon is installed on the current
 * platform so `@pdfs/lambda-pdf` automatically falls back to its built-in
 * WebAssembly Skia engine.
 */

import { createRequire } from "node:module";

function toUint8Array(value) {
  if (value instanceof Uint8Array) {
    // Normalize Node.js Buffer subclasses to plain Uint8Array view without copying.
    return new Uint8Array(value.buffer, value.byteOffset, value.byteLength);
  }
  throw new TypeError(
    "Native PDF addon must return a Uint8Array or Node.js Buffer.",
  );
}

function extractRenderer(mod) {
  if (!mod || (typeof mod !== "object" && typeof mod !== "function")) {
    return null;
  }
  const fn = typeof mod.renderPdfFromJson === "function"
    ? mod.renderPdfFromJson
    : typeof mod.renderPdfNative === "function"
    ? mod.renderPdfNative
    : typeof mod.default === "function"
    ? mod.default
    : typeof mod.default?.renderPdfFromJson === "function"
    ? mod.default.renderPdfFromJson
    : typeof mod === "function"
    ? mod
    : null;
  if (!fn) {
    return null;
  }
  return async (requestJson) => toUint8Array(await fn(requestJson));
}

/**
 * Attempts to resolve and load a native `@pdfs/lambda-pdf` renderer addon.
 *
 * Lookup order:
 * 1. Explicit `options.addonPath` / `options.specifier` (if provided).
 * 2. Platform package `@pdfs/lambda-pdf-native-${process.platform}-${process.arch}`.
 * 3. Meta package `@pdfs/lambda-pdf-native`.
 *
 * @param {{ addonPath?: string; specifier?: string }} [options]
 * @returns {Promise<((requestJson: string) => Promise<Uint8Array>) | null>}
 */
export async function loadNativeRenderer(options = {}) {
  const candidates = [];
  if (typeof options.addonPath === "string" && options.addonPath.length > 0) {
    candidates.push(options.addonPath);
  }
  if (typeof options.specifier === "string" && options.specifier.length > 0) {
    candidates.push(options.specifier);
  }
  if (candidates.length === 0) {
    if (typeof process?.platform === "string" && typeof process?.arch === "string") {
      candidates.push(
        `@pdfs/lambda-pdf-native-${process.platform}-${process.arch}`,
      );
    }
    candidates.push("@pdfs/lambda-pdf-native");
  }

  const req = createRequire(import.meta.url);
  for (const spec of candidates) {
    try {
      const loaded = await import(spec);
      const renderer = extractRenderer(loaded);
      if (renderer) {
        return renderer;
      }
    } catch {
      // Fall through to CommonJS / `.node` native addon require().
    }
    try {
      const loaded = req(spec);
      const renderer = extractRenderer(loaded);
      if (renderer) {
        return renderer;
      }
    } catch {
      // Try next candidate.
    }
  }
  return null;
}

/**
 * Loads the optional native addon (if available) and registers it via
 * `registerNativeRenderer` from `@pdfs/lambda-pdf`.
 *
 * Returns `true` when the native renderer was registered, or `false` when no
 * compatible addon was found (leaving the default WebAssembly engine active).
 *
 * @param {(renderer: ((requestJson: string) => Uint8Array | Promise<Uint8Array>) | null) => void} registerNativeRenderer
 * @param {{ addonPath?: string; specifier?: string }} [options]
 * @returns {Promise<boolean>}
 */
export async function tryRegisterNativeRenderer(
  registerNativeRenderer,
  options = {},
) {
  if (typeof registerNativeRenderer !== "function") {
    throw new TypeError(
      "tryRegisterNativeRenderer() requires registerNativeRenderer from @pdfs/lambda-pdf.",
    );
  }
  const renderer = await loadNativeRenderer(options);
  if (!renderer) {
    return false;
  }
  registerNativeRenderer(renderer);
  return true;
}

export default loadNativeRenderer;
