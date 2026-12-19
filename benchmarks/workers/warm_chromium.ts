/**
 * Warm steady-state benchmark worker for headless Chromium via native CDP.
 *
 * Reuses one warm `CdpBrowser` process while opening and closing a fresh page
 * target per iteration to mirror real-world serverless/worker pooling.
 *
 * Usage:
 *   deno run -A benchmarks/workers/warm_chromium.ts \
 *     --html-file <path> --opts-json <json> --chrome-path <path> [--iterations 15] [--pages 1] [--media-type print|screen]
 */

import type { PDFOptions } from "../../mod.ts";
import type { WarmSteadyStateResult } from "../schema.ts";
import { CdpBrowser } from "../lib/chromium_runner.ts";
import { measureProcessTreePssKb } from "../lib/resource_harness.ts";
import { computeLatencyStats, computeOlsSlope, round2 } from "../lib/stats.ts";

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
  const opts = JSON.parse(optsJson) as PDFOptions;

  const profileDir = await Deno.makeTempDir({ prefix: "cdp-warm-" });
  let browser: CdpBrowser | null = null;

  try {
    browser = await CdpBrowser.launch(chromePath, profileDir);

    for (let i = 0; i < warmup; i++) {
      await browser.renderPdf(html, opts, mediaType);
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
      const render = await browser.renderPdf(html, opts, mediaType);
      const elapsed = performance.now() - t0;
      if (render.bytes.byteLength < 5) {
        throw new Error(`Invalid Chromium PDF output on iter ${i}`);
      }
      latencies.push(elapsed);

      const pssKb = await measureProcessTreePssKb(browser.pid);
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
    const batchSec = Math.max(0.0001, (performance.now() - tBatch0) / 1000);
    const stats = computeLatencyStats(latencies);

    const result: WarmSteadyStateResult = {
      engine: "chromium",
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
    await Deno.remove(profileDir, { recursive: true }).catch(() => undefined);
  }
}

await main();
