/**
 * Cold-start benchmark worker for `@pdfs/lambda-pdf` running natively on Node.js.
 *
 * Usage:
 *   node benchmarks/workers/cold_lambda_pdf_node.mjs \
 *     --html-file <path> --opts-json <json> [--media-type print|screen]
 */

import { webcrypto } from "node:crypto";
import { readFileSync } from "node:fs";
import { performance } from "node:perf_hooks";
import process from "node:process";

if (typeof globalThis.crypto === "undefined") {
  Object.defineProperty(globalThis, "crypto", {
    value: webcrypto,
    configurable: true,
  });
}

const CSS_DPI = 96;
const UNIT_TO_PX = {
  "": 1,
  px: 1,
  in: CSS_DPI,
  cm: CSS_DPI / 2.54,
  mm: CSS_DPI / 25.4,
  pt: CSS_DPI / 72,
  pc: 16,
};

const PAPER_INCHES = {
  letter: { width: 8.5, height: 11 },
  legal: { width: 8.5, height: 14 },
  tabloid: { width: 11, height: 17 },
  ledger: { width: 17, height: 11 },
  a0: { width: 33.1102, height: 46.811 },
  a1: { width: 23.3858, height: 33.1102 },
  a2: { width: 16.5354, height: 23.3858 },
  a3: { width: 11.6929, height: 16.5354 },
  a4: { width: 8.2677, height: 11.6929 },
  a5: { width: 5.8268, height: 8.2677 },
  a6: { width: 4.1339, height: 5.8268 },
};

const VM_HWM_RE = /^VmHWM:\s+(\d+)\s+kB/m;

function round2(n) {
  return Number.isFinite(n) ? Math.round(n * 100) / 100 : 0;
}

function readSelfVmHwmMb(fallbackRssMb) {
  try {
    const statusText = readFileSync("/proc/self/status", "utf8");
    const match = VM_HWM_RE.exec(statusText);
    if (match) {
      return round2(Number.parseInt(match[1], 10) / 1024);
    }
  } catch {
    // Non-Linux platforms or unavailable procfs: fall back to current RSS.
  }
  return fallbackRssMb;
}

function parseLengthPx(value, defaultPx = 0) {
  if (value === undefined || value === null || value === "") {
    return defaultPx;
  }
  if (typeof value === "number") {
    return value;
  }
  const match = /^([+-]?(?:\d+\.?\d*|\.\d+))\s*([a-z%]*)$/i.exec(
    String(value).trim(),
  );
  if (!match) {
    return defaultPx;
  }
  const unit = match[2].toLowerCase();
  const factor = Object.prototype.hasOwnProperty.call(UNIT_TO_PX, unit)
    ? UNIT_TO_PX[unit]
    : 1;
  return Number(match[1]) * factor;
}

function resolvePaper(opts) {
  const hasExplicitSize = opts.format !== undefined ||
    opts.width !== undefined ||
    opts.height !== undefined;
  let widthPx = PAPER_INCHES.letter.width * CSS_DPI;
  let heightPx = PAPER_INCHES.letter.height * CSS_DPI;

  if (typeof opts.format === "string") {
    const key = opts.format.trim().toLowerCase();
    if (Object.prototype.hasOwnProperty.call(PAPER_INCHES, key)) {
      widthPx = PAPER_INCHES[key].width * CSS_DPI;
      heightPx = PAPER_INCHES[key].height * CSS_DPI;
    }
  } else {
    if (opts.width !== undefined) widthPx = parseLengthPx(opts.width, widthPx);
    if (opts.height !== undefined) {
      heightPx = parseLengthPx(opts.height, heightPx);
    }
  }

  if (opts.landscape === true) {
    const tmp = widthPx;
    widthPx = heightPx;
    heightPx = tmp;
  }
  return { widthPx, heightPx, hasExplicitSize };
}

function parseArgs(argv) {
  let htmlFile = "";
  let optsJson = "{}";
  let mediaType = "print";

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

async function main() {
  const { htmlFile, optsJson, mediaType } = parseArgs(process.argv.slice(2));
  const html = readFileSync(htmlFile, "utf8");
  const opts = JSON.parse(optsJson);

  const tTotal0 = performance.now();

  const tImport0 = performance.now();
  const { instantiateFromModule } = await import(
    "../../_wasm/lambda_pdf_wasm_runtime.mjs"
  );
  const moduleImportMs = performance.now() - tImport0;

  const tInit0 = performance.now();
  const wasmBytes = readFileSync(
    new URL("../../_wasm/lambda_pdf_wasm.wasm", import.meta.url),
  );
  const compiledModule = new WebAssembly.Module(wasmBytes);
  const mod = await instantiateFromModule(compiledModule);
  const wasmInitMs = performance.now() - tInit0;

  const tRender0 = performance.now();
  const paper = resolvePaper(opts);
  const margin = opts.margin ?? {};
  const payload = JSON.stringify({
    html,
    widthPx: paper.widthPx,
    heightPx: paper.heightPx,
    scale: typeof opts.scale === "number" ? opts.scale : 1,
    marginTopPx: parseLengthPx(margin.top, 0),
    marginRightPx: parseLengthPx(margin.right, 0),
    marginBottomPx: parseLengthPx(margin.bottom, 0),
    marginLeftPx: parseLengthPx(margin.left, 0),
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
    const header = new TextDecoder().decode(pdfBytes.subarray(0, 5));
    if (header !== "%PDF-") {
      throw new Error(`Invalid PDF output (${pdfBytesLen} bytes).`);
    }
  } finally {
    mod._lambda_pdf_dealloc(reqPtr, encoded.length);
    mod._lambda_pdf_clear();
  }

  const firstRenderMs = performance.now() - tRender0;
  const totalMs = performance.now() - tTotal0;
  const rssMb = round2(process.memoryUsage().rss / (1024 * 1024));
  const vmHwmMb = readSelfVmHwmMb(rssMb);

  console.log(JSON.stringify({
    engine: "lambda-pdf-node",
    moduleImportMs: round2(moduleImportMs),
    wasmInitMs: round2(wasmInitMs),
    firstRenderMs: round2(firstRenderMs),
    totalMs: round2(totalMs),
    rssMb,
    vmHwmMb,
    pdfBytes: pdfBytesLen,
  }));
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
