/**
 * Default WebAssembly loader for Deno, Node.js 18+, AWS Lambda, and Bun.
 *
 * On filesystem runtimes (Deno, Node.js, Bun), reads the adjacent
 * `_wasm/lambda_pdf_wasm.wasm` binary directly and loads only the lightweight
 * `_wasm/lambda_pdf_wasm_runtime.mjs` glue (~20 KB), avoiding parsing and
 * retaining the 3.89 MB inline base64 fallback bundle in V8 memory.
 *
 * Seamlessly falls back to the self-contained deflate-raw/base64 ESM bundle
 * (`_wasm/lambda_pdf_wasm.mjs`) in single-file bundles, remote HTTP/JSR
 * imports without a local `.wasm` file, or restricted environments.
 *
 * @module
 */

import type { LambdaPdfWasmModule } from "../_wasm/lambda_pdf_wasm.d.ts";
import {
  hasWasmLoader,
  registerWasmLoader,
  renderPdfWasm,
} from "./wasm_bridge.ts";

interface DenoReadFileLike {
  readFile?: (path: URL | string) => Promise<Uint8Array>;
}

interface NodeProcessLike {
  versions?: {
    node?: string;
  };
}

interface NodeFsPromisesReadLike {
  readFile(path: URL): Promise<Uint8Array>;
}

interface NodeCryptoLike {
  webcrypto: Crypto;
}

let cachedDiskModulePromise: Promise<WebAssembly.Module> | null = null;
let diskLoadFailed = false;

async function ensureWebCrypto(): Promise<void> {
  if (typeof globalThis.crypto === "undefined") {
    const cryptoSpec = "node:" + "crypto";
    const nodeCrypto = (await import(cryptoSpec)) as NodeCryptoLike;
    Object.defineProperty(globalThis, "crypto", {
      value: nodeCrypto.webcrypto,
      configurable: true,
    });
  }
}

async function tryReadAdjacentWasmBytes(): Promise<Uint8Array | null> {
  if (
    typeof import.meta?.url !== "string" ||
    !import.meta.url.startsWith("file:")
  ) {
    return null;
  }

  const wasmUrl = new URL("../_wasm/lambda_pdf_wasm.wasm", import.meta.url);
  const g = globalThis as {
    Deno?: DenoReadFileLike;
    process?: NodeProcessLike;
  };

  if (typeof g.Deno?.readFile === "function") {
    return await g.Deno.readFile(wasmUrl);
  }

  if (typeof g.process?.versions?.node === "string") {
    const fsSpec = "node:" + "fs/promises";
    const fs = (await import(fsSpec)) as NodeFsPromisesReadLike;
    const buf = await fs.readFile(wasmUrl);
    return new Uint8Array(buf.buffer, buf.byteOffset, buf.byteLength);
  }

  return null;
}

async function compileWasmBytes(
  bytes: Uint8Array,
): Promise<WebAssembly.Module> {
  try {
    // Synchronous module creation uses V8's lazy compilation path without
    // spawning speculative multi-threaded background compilation jobs,
    // reducing cold-start peak PSS by ~10-15 MB on Deno/Node.
    return new WebAssembly.Module(bytes as BufferSource);
  } catch {
    // Browsers restrict synchronous compilation above 4 KB on the main thread.
    return await WebAssembly.compile(bytes as BufferSource);
  }
}

async function tryLoadFromDisk(
  forceFresh: boolean,
): Promise<LambdaPdfWasmModule | null> {
  if (diskLoadFailed) {
    return null;
  }

  try {
    if (cachedDiskModulePromise === null) {
      cachedDiskModulePromise = (async (): Promise<WebAssembly.Module> => {
        const bytes = await tryReadAdjacentWasmBytes();
        if (bytes === null) {
          throw new Error("Adjacent .wasm binary is not available on disk.");
        }
        return await compileWasmBytes(bytes);
      })();
    }

    const [compiledModule, runtimeMod] = await Promise.all([
      cachedDiskModulePromise,
      import("../_wasm/lambda_pdf_wasm_runtime.mjs"),
      ensureWebCrypto(),
    ]);
    return await runtimeMod.instantiateFromModule(compiledModule, forceFresh);
  } catch {
    cachedDiskModulePromise = null;
    diskLoadFailed = true;
    return null;
  }
}

/**
 * Loads the default WebAssembly Skia module, preferring direct `.wasm` disk
 * loading on filesystem runtimes and falling back to the inline ESM bundle.
 */
export async function loadDefaultWasmModule(
  forceFresh: boolean = false,
): Promise<LambdaPdfWasmModule> {
  const diskInstance = await tryLoadFromDisk(forceFresh);
  if (diskInstance !== null) {
    return diskInstance;
  }
  const inlineMod = await import("../_wasm/lambda_pdf_wasm.mjs");
  return await inlineMod.instantiate(forceFresh);
}

/**
 * Registers the default lazy Wasm loader if no loader has been registered yet.
 */
export function ensureDefaultWasmLoader(): void {
  if (!hasWasmLoader()) {
    registerWasmLoader((forceFresh: boolean) =>
      loadDefaultWasmModule(forceFresh)
    );
  }
}

ensureDefaultWasmLoader();

export { renderPdfWasm };
