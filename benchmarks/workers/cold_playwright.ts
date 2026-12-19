/**
 * Cold-start benchmark worker for real Playwright (`npm:playwright-core@1.66.1`,
 * https://playwright.dev/) driving headless Chromium.
 *
 * Usage:
 *   deno run -A benchmarks/workers/cold_playwright.ts \
 *     --html-file <path> --opts-json <json> --chrome-path <path> [--media-type print|screen]
 */

import type { Browser } from "npm:playwright-core@1.66.1";
import type { PDFOptions } from "../../mod.ts";
import { measureProcessTreePssKb } from "../lib/resource_harness.ts";
import { round2 } from "../lib/stats.ts";

const CHROME_ARGS = [
  "--no-sandbox",
  "--disable-setuid-sandbox",
  "--disable-dev-shm-usage",
  "--disable-gpu",
];

function parseArgs(argv: string[]): {
  htmlFile: string;
  optsJson: string;
  chromePath: string;
  mediaType: "print" | "screen";
} {
  let htmlFile = "";
  let optsJson = "{}";
  let chromePath = "";
  let mediaType: "print" | "screen" = "print";

  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--html-file" && argv[i + 1]) {
      htmlFile = argv[++i];
    } else if (arg === "--opts-json" && argv[i + 1]) {
      optsJson = argv[++i];
    } else if (arg === "--chrome-path" && argv[i + 1]) {
      chromePath = argv[++i];
    } else if (arg === "--media-type" && argv[i + 1]) {
      const val = argv[++i];
      if (val === "screen" || val === "print") {
        mediaType = val;
      }
    }
  }
  if (!htmlFile || !chromePath) {
    throw new Error("Missing required --html-file or --chrome-path argument.");
  }
  return { htmlFile, optsJson, chromePath, mediaType };
}

function toPlaywrightPdfOptions(opts: PDFOptions): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  if (opts.scale !== undefined) out.scale = opts.scale;
  if (opts.displayHeaderFooter !== undefined) {
    out.displayHeaderFooter = opts.displayHeaderFooter;
  }
  if (opts.headerTemplate !== undefined) {
    out.headerTemplate = opts.headerTemplate;
  }
  if (opts.footerTemplate !== undefined) {
    out.footerTemplate = opts.footerTemplate;
  }
  if (opts.printBackground !== undefined) {
    out.printBackground = opts.printBackground;
  }
  if (opts.landscape !== undefined) out.landscape = opts.landscape;
  if (opts.pageRanges !== undefined) out.pageRanges = opts.pageRanges;
  if (opts.format !== undefined) out.format = opts.format;
  if (opts.width !== undefined) out.width = opts.width;
  if (opts.height !== undefined) out.height = opts.height;
  if (opts.preferCSSPageSize !== undefined) {
    out.preferCSSPageSize = opts.preferCSSPageSize;
  }
  if (opts.margin !== undefined) out.margin = opts.margin;
  if (opts.tagged !== undefined) out.tagged = opts.tagged;
  if (opts.outline !== undefined) out.outline = opts.outline;
  return out;
}

async function main(): Promise<void> {
  const { htmlFile, optsJson, chromePath, mediaType } = parseArgs(Deno.args);
  const html = await Deno.readTextFile(htmlFile);
  const opts = toPlaywrightPdfOptions(JSON.parse(optsJson) as PDFOptions);

  const tTotal0 = performance.now();
  let browser: Browser | null = null;

  try {
    const tImport0 = performance.now();
    const { chromium: pwChromium } = await import("npm:playwright-core@1.66.1");
    const importMs = performance.now() - tImport0;

    const tLaunch0 = performance.now();
    browser = await pwChromium.launch({
      executablePath: chromePath,
      headless: true,
      args: CHROME_ARGS,
    });
    const launchMs = performance.now() - tLaunch0;

    const tPage0 = performance.now();
    const page = await browser.newPage();
    const newPageMs = performance.now() - tPage0;

    const tContent0 = performance.now();
    await page.emulateMedia({ media: mediaType });
    await page.setContent(html, { waitUntil: "load" });
    const setContentMs = performance.now() - tContent0;

    const tPdf0 = performance.now();
    const pdfBytes = await page.pdf(opts);
    const pdfMs = performance.now() - tPdf0;

    if (
      pdfBytes.byteLength < 5 ||
      new TextDecoder().decode(pdfBytes.subarray(0, 5)) !== "%PDF-"
    ) {
      throw new Error(
        `Invalid Playwright PDF output (${pdfBytes.byteLength} bytes).`,
      );
    }

    const pssKb = await measureProcessTreePssKb(Deno.pid);

    const tClose0 = performance.now();
    await page.close();
    await browser.close();
    browser = null;
    const closeMs = performance.now() - tClose0;
    const totalMs = performance.now() - tTotal0;

    console.log(JSON.stringify({
      engine: "playwright",
      competitorLabel: "Playwright (playwright.dev)",
      importMs: round2(importMs),
      launchMs: round2(launchMs),
      newPageMs: round2(newPageMs),
      setContentMs: round2(setContentMs),
      pdfMs: round2(pdfMs),
      closeMs: round2(closeMs),
      totalMs: round2(totalMs),
      peakPssMb: round2(pssKb / 1024),
      pdfBytes: pdfBytes.byteLength,
    }));
  } finally {
    if (browser) {
      await browser.close().catch(() => undefined);
    }
  }
}

await main();
