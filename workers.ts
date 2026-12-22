/**
 * `@pdfs/lambda-pdf/workers` — Cloudflare Workers & Edge Runtime entrypoint.
 *
 * Zero Chromium, zero `nodejs_compat` flag required, zero dynamic
 * `WebAssembly.compile(bytes)` calls, and zero inline base64 Wasm bloat:
 * Wrangler bundles only ~20 KB gzipped JS plus the static `.wasm` binary
 * (~7.4 MiB, of the 64 MiB a Worker may have). Production use needs the Workers
 * Paid plan: the Free plan stops requests that regularly take more than 10 ms of
 * CPU time, which is less than a styled invoice takes.
 *
 * @example Cloudflare Worker (ES Module format)
 * ```ts
 * import wasm from "../node_modules/@pdfs/lambda-pdf/_wasm/lambda_pdf_wasm.wasm";
 * import { init, pdf } from "@pdfs/lambda-pdf/workers";
 *
 * init(wasm);
 *
 * export default {
 *   async fetch(_request: Request): Promise<Response> {
 *     const bytes = await pdf("<h1>Hello from Cloudflare Workers!</h1>", {
 *       format: "A4",
 *       printBackground: true,
 *     });
 *     return new Response(bytes, {
 *       headers: { "content-type": "application/pdf" },
 *     });
 *   },
 * };
 * ```
 *
 * @module
 */

import { instantiateFromModule } from "./_wasm/lambda_pdf_wasm_runtime.mjs";
import { Browser, launch } from "./src/browser.ts";
import { createPdfReadableStream } from "./src/io.ts";
import { Page } from "./src/page.ts";
import type { PDFOptions } from "./src/types.ts";
import { registerWasmLoader } from "./src/wasm_bridge.ts";

export { Browser, launch, Page };

export { PDFMemoryLimitError } from "./src/wasm_bridge.ts";

export {
  PAPER_FORMATS_INCHES,
  PAPER_FORMATS_PT,
  PAPER_FORMATS_PX,
} from "./src/paper.ts";

export type {
  AssetSecurityOptions,
  CookieParam,
  CustomFontInput,
  FrameAddStyleTagOptions,
  GoToOptions,
  LaunchOptions,
  LowerCasePaperFormat,
  MediaFeature,
  NetworkPolicy,
  PaperFormat,
  PDFAttachment,
  PDFAttachmentRelationship,
  PDFEncryptionOptions,
  PDFEncryptionPermissions,
  PDFMargin,
  PDFMetadata,
  PDFOptions,
  PdfOptions,
  PDFSignCallback,
  PuppeteerLifeCycleEvent,
  RenderWarning,
  RenderWarningCallback,
  RenderWarningCode,
  Viewport,
  WaitForOptions,
} from "./src/types.ts";

let registeredModule: WebAssembly.Module | null = null;

/**
 * Registers a statically imported, pre-compiled `WebAssembly.Module` for
 * Cloudflare Workers and other edge runtimes that disallow dynamic Wasm
 * compilation from bytes.
 *
 * Safe to call at module top-level: instantiation is deferred lazily until the
 * first `pdf()` or `page.pdf()` call inside a request handler (`fetch`), so
 * global-scope startup stays < 1 ms with zero disallowed global-scope ops.
 *
 * @param wasmModule - Static `WebAssembly.Module` imported from `.wasm`.
 * @throws {TypeError} If `wasmModule` is not a `WebAssembly.Module`.
 */
export function init(wasmModule: WebAssembly.Module): void {
  if (!(wasmModule instanceof WebAssembly.Module)) {
    throw new TypeError(
      'init() requires a pre-compiled WebAssembly.Module (e.g. `import wasm from "../node_modules/@pdfs/lambda-pdf/_wasm/lambda_pdf_wasm.wasm"`).',
    );
  }
  if (registeredModule === wasmModule) {
    return;
  }
  registeredModule = wasmModule;
  registerWasmLoader((forceFresh: boolean) =>
    instantiateFromModule(wasmModule, forceFresh)
  );
}

/**
 * Convenience functional entry point that renders an HTML string directly to
 * PDF bytes without manually managing a {@link Browser} or {@link Page}.
 *
 * Call {@link init} once with your statically imported `WebAssembly.Module`
 * before invoking `pdf()`.
 *
 * @param html - HTML document markup to render.
 * @param options - Optional Puppeteer-compatible PDF options.
 * @returns Complete PDF document bytes as a `Uint8Array`.
 */
export async function pdf(
  html: string,
  options?: PDFOptions,
): Promise<Uint8Array> {
  const page = new Page();
  try {
    await page.setContent(html);
    return await page.pdf(options);
  } finally {
    await page.close();
  }
}

/**
 * Convenience functional entry point that renders an HTML string directly to a
 * Web `ReadableStream<Uint8Array>` of PDF bytes.
 *
 * @param html - HTML document markup to render.
 * @param options - Optional Puppeteer-compatible PDF options.
 * @returns A readable stream yielding chunks of the generated PDF.
 */
export async function createPDFStream(
  html: string,
  options?: PDFOptions,
): Promise<ReadableStream<Uint8Array>> {
  const bytes = await pdf(html, options);
  return createPdfReadableStream(bytes);
}

/**
 * Default Puppeteer-compatible namespace export for Cloudflare Workers.
 */
const puppeteer: {
  readonly init: typeof init;
  readonly launch: typeof launch;
  readonly pdf: typeof pdf;
  readonly createPDFStream: typeof createPDFStream;
} = {
  init,
  launch,
  pdf,
  createPDFStream,
};

export default puppeteer;
