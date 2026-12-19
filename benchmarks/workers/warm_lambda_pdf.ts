/**
 * Warm steady-state benchmark worker for `@pdfs/lambda-pdf`.
 *
 * Runs warmup renders followed by `N` sequential renders in a single warm Deno
 * process, recording latency distribution, throughput, and RSS/heap leak slopes.
 *
 * Usage:
 *   deno run -A benchmarks/workers/warm_lambda_pdf.ts \
 *     --html-file <path> --opts-json <json> [--iterations 30] [--pages 1] [--media-type print|screen]
 */

import puppeteer, { type PDFOptions } from "../../mod.ts";
import type { WarmSteadyStateResult } from "../schema.ts";
import { measureProcessTreePssKb } from "../lib/resource_harness.ts";
import { computeLatencyStats, computeOlsSlope, round2 } from "../lib/stats.ts";

function parseArgs(argv: string[]): {
  htmlFile: string;
  optsJson: string;
  iterations: number;
  warmup: number;
  pages: number;
  mediaType: "print" | "screen";
} {
  let htmlFile = "";
  let optsJson = "{}";
  let iterations = 30;
  let warmup = 3;
  let pages = 1;
  let mediaType: "print" | "screen" = "print";

  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--html-file" && argv[i + 1]) {
      htmlFile = argv[++i];
    } else if (arg === "--opts-json" && argv[i + 1]) {
      optsJson = argv[++i];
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
  if (!htmlFile) {
    throw new Error("Missing required --html-file argument.");
  }
  return { htmlFile, optsJson, iterations, warmup, pages, mediaType };
}

async function renderOne(
  browser: Awaited<ReturnType<typeof puppeteer.launch>>,
  html: string,
  opts: PDFOptions,
  mediaType: "print" | "screen",
): Promise<Uint8Array> {
  const page = await browser.newPage();
  try {
    await page.emulateMediaType(mediaType);
    await page.setContent(html);
    return await page.pdf(opts);
  } finally {
    await page.close();
  }
}

async function main(): Promise<void> {
  const { htmlFile, optsJson, iterations, warmup, pages, mediaType } =
    parseArgs(Deno.args);
  const html = await Deno.readTextFile(htmlFile);
  const opts = JSON.parse(optsJson) as PDFOptions;

  const browser = await puppeteer.launch();
  try {
    for (let i = 0; i < warmup; i++) {
      await renderOne(browser, html, opts, mediaType);
    }

    const latencies: number[] = [];
    const memorySeriesMb: Array<{
      iter: number;
      rssMb: number;
      heapUsedMb: number;
    }> = [];
    const rssPoints: Array<{ x: number; y: number }> = [];
    const heapPoints: Array<{ x: number; y: number }> = [];
    let peakPssKb = 0;

    const tBatch0 = performance.now();
    for (let i = 0; i < iterations; i++) {
      const t0 = performance.now();
      const bytes = await renderOne(browser, html, opts, mediaType);
      const elapsed = performance.now() - t0;
      if (bytes.byteLength < 5) {
        throw new Error(`Invalid PDF bytes on iter ${i}`);
      }
      latencies.push(elapsed);

      const mem = Deno.memoryUsage();
      const pssKb = await measureProcessTreePssKb(Deno.pid);
      if (pssKb > peakPssKb) peakPssKb = pssKb;
      const heapKb = mem.heapUsed / 1024;
      rssPoints.push({ x: i, y: pssKb });
      heapPoints.push({ x: i, y: heapKb });
      memorySeriesMb.push({
        iter: i + 1,
        rssMb: round2(pssKb / 1024),
        heapUsedMb: round2(heapKb / 1024),
      });
    }
    const batchSec = Math.max(
      0.0001,
      latencies.reduce((acc, ms) => acc + ms, 0) / 1000,
    );
    const stats = computeLatencyStats(latencies);
    const peakPssMb = round2(peakPssKb / 1024);

    const result: WarmSteadyStateResult = {
      engine: "lambda-pdf",
      iterations,
      stats,
      pdfsPerSec: round2(iterations / batchSec),
      pagesPerSec: round2((iterations * pages) / batchSec),
      peakPssMb,
      rssSlopeKbPerIter: round2(computeOlsSlope(rssPoints)),
      heapSlopeKbPerIter: round2(computeOlsSlope(heapPoints)),
      memorySeriesMb,
    };

    console.log(JSON.stringify(result));
  } finally {
    await browser.close();
  }
}

await main();
