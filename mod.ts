/**
 * `@pdfs/lambda-pdf` — Lightweight, Puppeteer-compatible HTML-to-PDF rendering
 * engine powered by Skia & WebAssembly.
 *
 * Runs with zero Chromium binary in AWS Lambda, Deno, Node.js, Bun, and Web
 * Workers.
 *
 * @example Functional API
 * ```ts
 * import { pdf } from "@pdfs/lambda-pdf";
 *
 * const bytes = await pdf("<h1>Hello, Lambda PDF!</h1>", {
 *   format: "A4",
 *   printBackground: true,
 *   margin: { top: "20mm", bottom: "20mm", left: "15mm", right: "15mm" },
 * });
 * ```
 *
 * @example Puppeteer drop-in API
 * ```ts
 * import puppeteer from "@pdfs/lambda-pdf";
 *
 * const browser = await puppeteer.launch();
 * const page = await browser.newPage();
 * await page.setContent("<h1>Invoice #1042</h1>");
 * const bytes = await page.pdf({ format: "Letter", printBackground: true });
 * await browser.close();
 * ```
 *
 * @module
 */

import { ensureDefaultWasmLoader } from "./src/wasm.ts";
import { Browser, launch as baseLaunch } from "./src/browser.ts";
import { createPdfReadableStream } from "./src/io.ts";
import { Page } from "./src/page.ts";
import type { LaunchOptions, PDFOptions } from "./src/types.ts";

ensureDefaultWasmLoader();

export { Browser, Page };

/**
 * Launches a lightweight, Puppeteer-compatible {@link Browser} instance backed
 * by WebAssembly and Skia (no Chromium binary required).
 *
 * Ensures the default WebAssembly loader is registered even when tree-shaking
 * bundlers import only `{ launch }` from `@pdfs/lambda-pdf`.
 *
 * @param options - Optional Puppeteer-compatible launch options.
 */
export function launch(options?: LaunchOptions): Promise<Browser> {
  ensureDefaultWasmLoader();
  return baseLaunch(options);
}

export {
  hasNativeRenderer,
  type NativePdfRenderer,
  PDFMemoryLimitError,
  registerNativeRenderer,
} from "./src/wasm_bridge.ts";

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

/**
 * Convenience functional entry point that renders an HTML string directly to
 * PDF bytes without manually managing a {@link Browser} or {@link Page}.
 *
 * @param html - HTML document markup to render.
 * @param options - Optional Puppeteer-compatible PDF options.
 * @returns Complete PDF document bytes as a `Uint8Array`.
 */
export async function pdf(
  html: string,
  options?: PDFOptions,
): Promise<Uint8Array> {
  ensureDefaultWasmLoader();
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
 * Default Puppeteer-compatible namespace export.
 */
const puppeteer: {
  readonly launch: typeof launch;
  readonly pdf: typeof pdf;
  readonly createPDFStream: typeof createPDFStream;
} = {
  launch,
  pdf,
  createPDFStream,
};

export default puppeteer;
