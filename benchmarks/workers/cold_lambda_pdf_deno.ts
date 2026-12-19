/**
 * Cold-start benchmark worker for `@pdfs/lambda-pdf` running on Deno.
 *
 * Usage:
 *   deno run -A benchmarks/workers/cold_lambda_pdf_deno.ts \
 *     --html-file <path> --opts-json <json> [--media-type print|screen]
 */

import type { PDFOptions } from "../../mod.ts";
import { readSelfVmHwmMb } from "../lib/resource_harness.ts";
import { round2 } from "../lib/stats.ts";

function parseArgs(argv: string[]): {
  htmlFile: string;
  optsJson: string;
  mediaType: "print" | "screen";
} {
  let htmlFile = "";
  let optsJson = "{}";
  let mediaType: "print" | "screen" = "print";

  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--html-file" && argv[i + 1]) {
      htmlFile = argv[++i];
    } else if (arg === "--opts-json" && argv[i + 1]) {
      optsJson = argv[++i];
    } else if (arg === "--media-type" && argv[i + 1]) {
      const val = argv[++i];
      if (val === "screen" || val === "print") {
        mediaType = val;
      }
    }
  }

  if (!htmlFile) {
    throw new Error("Missing required --html-file argument.");
  }
  return { htmlFile, optsJson, mediaType };
}

async function main(): Promise<void> {
  const { htmlFile, optsJson, mediaType } = parseArgs(Deno.args);
  const html = await Deno.readTextFile(htmlFile);
  const opts = JSON.parse(optsJson) as PDFOptions;

  const tTotal0 = performance.now();

  const tImport0 = performance.now();
  const [wasmMod, paperMod] = await Promise.all([
    import("../../_wasm/lambda_pdf_wasm.mjs"),
    import("../../src/paper.ts"),
  ]);
  const moduleImportMs = performance.now() - tImport0;

  const tInit0 = performance.now();
  const mod = await wasmMod.instantiate();
  const wasmInitMs = performance.now() - tInit0;

  const tRender0 = performance.now();
  const paper = paperMod.resolvePaperDimensionsPx(opts);
  const scale = paperMod.validateScale(opts.scale);
  const margin = opts.margin;
  const payload = JSON.stringify({
    html,
    widthPx: paper.widthPx,
    heightPx: paper.heightPx,
    scale,
    marginTopPx: paperMod.parseCssLengthToPx(margin?.top, 0),
    marginRightPx: paperMod.parseCssLengthToPx(margin?.right, 0),
    marginBottomPx: paperMod.parseCssLengthToPx(margin?.bottom, 0),
    marginLeftPx: paperMod.parseCssLengthToPx(margin?.left, 0),
    printBackground: opts.printBackground === true,
    omitBackground: opts.omitBackground === true,
    preferCssPageSize: opts.preferCSSPageSize === true,
    landscape: opts.landscape === true,
    hasExplicitSize: paper.hasExplicitSize,
    pageRanges: opts.pageRanges ?? "",
    displayHeaderFooter: opts.displayHeaderFooter === true,
    headerTemplate: opts.headerTemplate ?? "",
    footerTemplate: opts.footerTemplate ?? "",
    tagged: opts.tagged ?? true,
    outline: opts.outline === true,
    mediaType,
    mediaFeatures: [],
    viewportWidthPx: 800,
    viewportHeightPx: 600,
    url: "about:blank",
    dateStr: new Date().toISOString().slice(0, 10),
    extraCss: [],
    images: {},
    customFonts: [],
  });

  const encoded = new TextEncoder().encode(payload);
  const reqPtr = mod._lambda_pdf_alloc(encoded.length);
  if (reqPtr === 0 && encoded.length > 0) {
    throw new Error(`Wasm allocation failed for ${encoded.length} bytes.`);
  }

  let pdfBytesLen = 0;
  try {
    mod.HEAPU8.set(encoded, reqPtr);
    const status = mod._lambda_pdf_render(reqPtr, encoded.length);
    if (status !== 0) {
      const errPtr = mod._lambda_pdf_error_ptr();
      const errLen = mod._lambda_pdf_error_len();
      const errMsg = new TextDecoder().decode(
        mod.HEAPU8.slice(errPtr, errPtr + errLen),
      );
      throw new Error(`Wasm render failed (${status}): ${errMsg}`);
    }
    const outPtr = mod._lambda_pdf_result_ptr();
    const outLen = mod._lambda_pdf_result_len();
    const pdfBytes = mod.HEAPU8.slice(outPtr, outPtr + outLen);
    pdfBytesLen = pdfBytes.byteLength;
    if (
      pdfBytesLen < 5 ||
      new TextDecoder().decode(pdfBytes.subarray(0, 5)) !== "%PDF-"
    ) {
      throw new Error(`Invalid PDF output (${pdfBytesLen} bytes).`);
    }
  } finally {
    mod._lambda_pdf_dealloc(reqPtr, encoded.length);
    mod._lambda_pdf_clear();
  }
  const firstRenderMs = performance.now() - tRender0;
  const totalMs = performance.now() - tTotal0;
  const vmHwmMb = await readSelfVmHwmMb();

  const result = {
    engine: "lambda-pdf-deno",
    moduleImportMs: round2(moduleImportMs),
    wasmInitMs: round2(wasmInitMs),
    firstRenderMs: round2(firstRenderMs),
    totalMs: round2(totalMs),
    vmHwmMb,
    pdfBytes: pdfBytesLen,
  };
  console.log(JSON.stringify(result));
}

await main();
