/**
 * Warm steady-state benchmark worker for real Playwright (`npm:playwright-core@1.66.1`,
 * https://playwright.dev/) driving headless Chromium.
 *
 * Reuses one warm Playwright Chromium browser instance while opening and closing
 * a fresh page per iteration.
 *
 * Usage:
 *   deno run -A benchmarks/workers/warm_playwright.ts \
 *     --html-file <path> --opts-json <json> --chrome-path <path> [--iterations 15] [--pages 1] [--media-type print|screen]
 */

import {
  type Browser,
  chromium as pwChromium,
} from "npm:playwright-core@1.66.1";
import type { PDFOptions } from "../../mod.ts";
import type { WarmSteadyStateResult } from "../schema.ts";
import { measureProcessTreePssKb } from "../lib/resource_harness.ts";
import { computeLatencyStats, computeOlsSlope, round2 } from "../lib/stats.ts";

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
  iterations: number;
  warmup: number;
  pages: number;
  mediaType: "print" | "screen";
} {
  let htmlFile = "";
  let optsJson = "{}";
  let chromePath = "";
  let iterations = 15;
  let warmup = 2;
  let pages = 1;
  let mediaType: "print" | "screen" = "print";

  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--html-file" && argv[i + 1]) {
      htmlFile = argv[++i];
    } else if (arg === "--opts-json" && argv[i + 1]) {
      optsJson = argv[++i];
    } else if (arg === "--chrome-path" && argv[i + 1]) {
      chromePath = argv[++i];
    } else if (arg === "--iterations" && argv[i + 1]) {
      iterations = Math.max(1, Number.parseInt(argv[++i], 10));
    } else if (arg === "--warmup" && argv[i + 1]) {
      warmup = Math.max(0, Number.parseInt(argv[++i], 10));
    } else if (arg === "--pages" && argv[i + 1]) {
      pages = Math.max(1, Number.parseInt(argv[++i], 10));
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
  return {
    htmlFile,
    optsJson,
    chromePath,
    iterations,
    warmup,
    pages,
    mediaType,
  };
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

async function renderOnce(
  browser: Browser,
  html: string,
  opts: Record<string, unknown>,
  mediaType: "print" | "screen",
): Promise<Uint8Array> {
  const page = await browser.newPage();
  try {
    await page.emulateMedia({ media: mediaType });
    await page.setContent(html, { waitUntil: "load" });
    return await page.pdf(opts);
  } finally {
    await page.close().catch(() => undefined);
  }
}

async function main(): Promise<void> {
  const {
    htmlFile,
    optsJson,
    chromePath,
    iterations,
    warmup,
    pages,
    mediaType,
  } = parseArgs(Deno.args);
  const html = await Deno.readTextFile(htmlFile);
  const opts = toPlaywrightPdfOptions(JSON.parse(optsJson) as PDFOptions);

  let browser: Browser | null = null;

  try {
    browser = await pwChromium.launch({
      executablePath: chromePath,
      headless: true,
      args: CHROME_ARGS,
    });

    for (let i = 0; i < warmup; i++) {
      await renderOnce(browser, html, opts, mediaType);
    }

    const latencies: number[] = [];
    const memorySeriesMb: Array<{
      iter: number;
      rssMb: number;
      heapUsedMb: number;
    }> = [];
    const pssPoints: Array<{ x: number; y: number }> = [];
    let peakPssKb = 0;

    const tBatch0 = performance.now();
    for (let i = 0; i < iterations; i++) {
      const t0 = performance.now();
      const bytes = await renderOnce(browser, html, opts, mediaType);
      const elapsed = performance.now() - t0;
      if (bytes.byteLength < 5) {
        throw new Error(`Invalid Playwright PDF output on iter ${i}`);
      }
      latencies.push(elapsed);

      const pssKb = await measureProcessTreePssKb(Deno.pid);
      if (pssKb > peakPssKb) {
        peakPssKb = pssKb;
      }
      const pssMb = round2(pssKb / 1024);
      pssPoints.push({ x: i, y: pssKb });
      memorySeriesMb.push({
        iter: i + 1,
        rssMb: pssMb,
        heapUsedMb: pssMb,
      });
    }
    const batchSec = Math.max(
      0.0001,
      latencies.reduce((acc, ms) => acc + ms, 0) / 1000,
    );
    const stats = computeLatencyStats(latencies);

    const result: WarmSteadyStateResult = {
      engine: "playwright",
      competitorLabel: "Playwright (playwright.dev)",
      iterations,
      stats,
      pdfsPerSec: round2(iterations / batchSec),
      pagesPerSec: round2((iterations * pages) / batchSec),
      peakPssMb: round2(peakPssKb / 1024),
      rssSlopeKbPerIter: round2(computeOlsSlope(pssPoints)),
      heapSlopeKbPerIter: 0,
      memorySeriesMb,
    };

    console.log(JSON.stringify(result));
  } finally {
    if (browser) {
      await browser.close().catch(() => undefined);
    }
  }
}

await main();
