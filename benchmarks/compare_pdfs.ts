/**
 * Side-by-side workload comparison harness between `@pdfs/lambda-pdf` and
 * real Puppeteer (`npm:puppeteer-core@24.43.1`, https://pptr.dev/) driving
 * headless Chromium, combining latency, memory, PDF structure inspection,
 * text similarity, visual SSIM/RMSE, and PNG diff previews.
 */

import { join } from "node:path";
import realPuppeteer, {
  type Browser as RealPuppeteerBrowser,
  type PDFOptions as PuppeteerPdfOptions,
} from "npm:puppeteer-core@24.43.1";
import lambdaPdf, { type PDFOptions } from "../mod.ts";
import type { WorkloadComparison } from "./schema.ts";
import { inspectPdfBuffer } from "./lib/pdf_inspector.ts";
import {
  measureProcessTreePssKb,
  runMonitoredSubprocess,
} from "./lib/resource_harness.ts";
import { computeLatencyStats, round2 } from "./lib/stats.ts";
import { computeTextSimilarity } from "./lib/text_similarity.ts";
import { comparePdfVisuals } from "./lib/visual_metrics.ts";

const CHROME_ARGS = [
  "--no-sandbox",
  "--disable-setuid-sandbox",
  "--disable-dev-shm-usage",
  "--disable-gpu",
];

export interface CompareWorkloadInput {
  readonly id: string;
  readonly tier?: number;
  readonly name: string;
  readonly category: string;
  readonly description: string;
  readonly html: string;
  readonly pdfOptions: PDFOptions;
  readonly mediaType?: "print" | "screen";
}

function parseLastJsonLine<T>(stdout: string, label: string): T {
  const lines = stdout.trim().split("\n").map((l) => l.trim()).filter(Boolean);
  for (let i = lines.length - 1; i >= 0; i--) {
    if (lines[i].startsWith("{") && lines[i].endsWith("}")) {
      return JSON.parse(lines[i]) as T;
    }
  }
  throw new Error(`No JSON payload in ${label} output:\n${stdout.slice(-500)}`);
}

async function renderWithRealPuppeteer(
  browser: RealPuppeteerBrowser,
  html: string,
  pdfOptions: PDFOptions,
  mediaType: "print" | "screen",
): Promise<Uint8Array> {
  const page = await browser.newPage();
  try {
    await page.emulateMediaType(mediaType);
    await page.setContent(html, { waitUntil: "load" });
    return await page.pdf(pdfOptions as unknown as PuppeteerPdfOptions);
  } finally {
    await page.close().catch(() => undefined);
  }
}

/**
 * Runs both `@pdfs/lambda-pdf` and real Puppeteer (`puppeteer-core@24.43.1`) on
 * a single HTML workload, computes cold/warm speedups, inspects both PDFs,
 * measures text & visual fidelity, and writes preview PNGs to `previewDir`.
 */
export async function compareWorkload(
  input: CompareWorkloadInput,
  chromiumExec: string,
  previewDir: string,
  iterations = 5,
): Promise<WorkloadComparison> {
  const mediaType = input.mediaType ?? "print";
  const optsJson = JSON.stringify(input.pdfOptions);
  const workersDir = new URL("./workers/", import.meta.url).pathname;

  const tempDir = await Deno.makeTempDir({ prefix: `cmp-${input.id}-` });
  const htmlPath = join(tempDir, "input.html");
  const chromeProfileDir = join(tempDir, "pptr-profile");
  await Deno.writeTextFile(htmlPath, input.html);

  let chromeBrowser: RealPuppeteerBrowser | null = null;
  let chromePid: number | undefined;
  let lpBrowser: Awaited<ReturnType<typeof lambdaPdf.launch>> | null = null;

  try {
    // 1. Cold-start subprocess runs for both engines.
    const lpColdRun = await runMonitoredSubprocess([
      Deno.execPath(),
      "run",
      "-A",
      join(workersDir, "cold_lambda_pdf_deno.ts"),
      "--html-file",
      htmlPath,
      "--opts-json",
      optsJson,
      "--media-type",
      mediaType,
    ]);
    if (lpColdRun.code !== 0) {
      throw new Error(
        `lambda-pdf cold run failed for "${input.id}": ${lpColdRun.stderr}`,
      );
    }
    const lpColdData = parseLastJsonLine<{ totalMs: number }>(
      lpColdRun.stdout,
      `cold_lambda_pdf_deno(${input.id})`,
    );

    const crColdRun = await runMonitoredSubprocess([
      Deno.execPath(),
      "run",
      "-A",
      join(workersDir, "cold_chromium.ts"),
      "--html-file",
      htmlPath,
      "--opts-json",
      optsJson,
      "--chrome-path",
      chromiumExec,
      "--media-type",
      mediaType,
    ]);
    if (crColdRun.code !== 0) {
      throw new Error(
        `puppeteer cold run failed for "${input.id}": ${crColdRun.stderr}`,
      );
    }
    const crColdData = parseLastJsonLine<
      { totalMs: number; peakPssMb: number }
    >(
      crColdRun.stdout,
      `cold_chromium(${input.id})`,
    );

    // 2. Warm steady-state loop for lambda-pdf (also captures final PDF bytes).
    lpBrowser = await lambdaPdf.launch();
    const lpLatencies: number[] = [];
    let lpPdfBytes: Uint8Array = new Uint8Array(0);
    // Single warmup iteration
    {
      const p = await lpBrowser.newPage();
      await p.emulateMediaType(mediaType);
      await p.setContent(input.html);
      lpPdfBytes = await p.pdf(input.pdfOptions);
      await p.close();
    }
    for (let i = 0; i < iterations; i++) {
      const t0 = performance.now();
      const p = await lpBrowser.newPage();
      await p.emulateMediaType(mediaType);
      await p.setContent(input.html);
      lpPdfBytes = await p.pdf(input.pdfOptions);
      await p.close();
      lpLatencies.push(performance.now() - t0);
    }
    await lpBrowser.close();
    lpBrowser = null;
    const lpWarmStats = computeLatencyStats(lpLatencies);

    // 3. Warm steady-state loop for real Puppeteer (also captures final PDF bytes).
    chromeBrowser = await realPuppeteer.launch({
      executablePath: chromiumExec,
      headless: true,
      userDataDir: chromeProfileDir,
      args: CHROME_ARGS,
    });
    chromePid = chromeBrowser.process()?.pid;

    const crLatencies: number[] = [];
    let crPdfBytes: Uint8Array = new Uint8Array(0);
    let crPeakPssMb = crColdData.peakPssMb;
    // Single warmup iteration
    {
      crPdfBytes = await renderWithRealPuppeteer(
        chromeBrowser,
        input.html,
        input.pdfOptions,
        mediaType,
      );
    }
    for (let i = 0; i < iterations; i++) {
      const t0 = performance.now();
      crPdfBytes = await renderWithRealPuppeteer(
        chromeBrowser,
        input.html,
        input.pdfOptions,
        mediaType,
      );
      crLatencies.push(performance.now() - t0);
      if (chromePid !== undefined) {
        const pssMb = round2(
          (await measureProcessTreePssKb(chromePid)) / 1024,
        );
        if (pssMb > crPeakPssMb) {
          crPeakPssMb = pssMb;
        }
      }
    }
    await chromeBrowser.close();
    chromeBrowser = null;
    const crWarmStats = computeLatencyStats(crLatencies);

    // 4. Inspect both PDFs, compare extracted text & page-1 visuals.
    const [lpInspection, crInspection, visual] = await Promise.all([
      inspectPdfBuffer(lpPdfBytes),
      inspectPdfBuffer(crPdfBytes),
      comparePdfVisuals(lpPdfBytes, crPdfBytes, previewDir, input.id),
    ]);

    const textSim = computeTextSimilarity(
      lpInspection.extractedText,
      crInspection.extractedText,
    );

    const lpColdMs = round2(lpColdData.totalMs);
    const crColdMs = round2(crColdData.totalMs);
    const lpPeakPssMb = round2(Math.max(1, lpColdRun.peakPssMb));
    const finalCrPeakPssMb = round2(
      Math.max(1, crColdRun.peakPssMb, crPeakPssMb),
    );

    const speedupCold = lpColdMs > 0 ? round2(crColdMs / lpColdMs) : 0;
    const speedupWarm = lpWarmStats.p50Ms > 0
      ? round2(crWarmStats.p50Ms / lpWarmStats.p50Ms)
      : 0;
    const memoryReductionRatio = lpPeakPssMb > 0
      ? round2(finalCrPeakPssMb / lpPeakPssMb)
      : 0;

    return {
      id: input.id,
      ...(input.tier !== undefined ? { tier: input.tier } : {}),
      name: input.name,
      category: input.category,
      description: input.description,
      lambdaPdf: {
        coldStartMs: lpColdMs,
        warmP50Ms: lpWarmStats.p50Ms,
        warmP95Ms: lpWarmStats.p95Ms,
        peakPssMb: lpPeakPssMb,
        pdf: lpInspection.metrics,
      },
      chromium: {
        coldStartMs: crColdMs,
        warmP50Ms: crWarmStats.p50Ms,
        warmP95Ms: crWarmStats.p95Ms,
        peakPssMb: finalCrPeakPssMb,
        pdf: crInspection.metrics,
      },
      speedupCold,
      speedupWarm,
      memoryReductionRatio,
      comparison: {
        textJaccard: textSim.jaccard,
        textLevenshtein: textSim.levenshtein,
        visualSsim: visual.ssim,
        visualRmseSimilarity: visual.rmseSimilarity,
        pageCountMatch:
          lpInspection.metrics.pages === crInspection.metrics.pages,
        previewLambdaPdf: visual.previewLambdaPdf,
        previewChromium: visual.previewChromium,
        previewDiff: visual.previewDiff,
      },
    };
  } finally {
    if (lpBrowser) {
      await lpBrowser.close().catch(() => undefined);
    }
    if (chromeBrowser) {
      await chromeBrowser.close().catch(() => undefined);
      if (chromePid !== undefined) {
        try {
          Deno.kill(chromePid, "SIGKILL");
        } catch {
          // Process already exited.
        }
      }
    }
    await Deno.remove(tempDir, { recursive: true }).catch(() => undefined);
  }
}
