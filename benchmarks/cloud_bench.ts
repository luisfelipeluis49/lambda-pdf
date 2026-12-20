/**
 * Cloud Function Simulation benchmark orchestrator.
 *
 * Measures cold starts (Deno, Node.js, Chromium), warm steady-state throughput
 * & memory leak slopes, and 5-tier AWS Lambda memory-limit survival
 * (`128, 256, 512, 1024, 2048 MB`).
 */

import { join } from "node:path";
import type { PDFOptions } from "../mod.ts";
import type {
  ColdStartBreakdown,
  LambdaTierSimulation,
  WarmSteadyStateResult,
} from "./schema.ts";
import { runMonitoredSubprocess } from "./lib/resource_harness.ts";
import { computeLatencyStats, round2 } from "./lib/stats.ts";

const LAMBDA_TIERS: ReadonlyArray<{
  memoryMb: 128 | 256 | 512 | 1024 | 2048;
  vcpuEquivalent: number;
}> = [
  { memoryMb: 128, vcpuEquivalent: round2(128 / 1769) },
  { memoryMb: 256, vcpuEquivalent: round2(256 / 1769) },
  { memoryMb: 512, vcpuEquivalent: round2(512 / 1769) },
  { memoryMb: 1024, vcpuEquivalent: round2(1024 / 1769) },
  { memoryMb: 2048, vcpuEquivalent: round2(2048 / 1769) },
];

export interface CloudBenchOptions {
  readonly html: string;
  readonly pdfOptions: PDFOptions;
  readonly mediaType?: "print" | "screen";
  readonly pages?: number;
  readonly chromiumPath: string;
  readonly coldRuns?: number;
  readonly warmLambdaIterations?: number;
  readonly warmChromiumIterations?: number;
}

export interface CloudBenchResult {
  readonly coldStarts: ColdStartBreakdown[];
  readonly warmSteadyState: WarmSteadyStateResult[];
  readonly lambdaTiers: LambdaTierSimulation[];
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

function average(values: number[]): number {
  if (values.length === 0) {
    return 0;
  }
  return round2(values.reduce((acc, v) => acc + v, 0) / values.length);
}

interface LambdaColdWorkerJson {
  moduleImportMs: number;
  wasmInitMs: number;
  firstRenderMs: number;
  totalMs: number;
  vmHwmMb?: number;
  rssMb?: number;
}

interface BrowserColdWorkerJson {
  importMs?: number;
  launchMs: number;
  newPageMs: number;
  setContentMs: number;
  pdfMs: number;
  closeMs: number;
  totalMs: number;
  peakPssMb: number;
}

/**
 * Runs the complete Cloud Function simulation suite for a representative
 * document workload.
 */
export async function runCloudBench(
  options: CloudBenchOptions,
): Promise<CloudBenchResult> {
  const workersDir = new URL("./workers/", import.meta.url).pathname;
  const coldRuns = options.coldRuns ?? 5;
  const warmLambdaIterations = options.warmLambdaIterations ?? 30;
  const warmChromiumIterations = options.warmChromiumIterations ?? 15;
  const mediaType = options.mediaType ?? "print";
  const pages = options.pages ?? 1;
  const optsJson = JSON.stringify(options.pdfOptions);

  const tempDir = await Deno.makeTempDir({ prefix: "lambda-pdf-cloudbench-" });
  const htmlPath = join(tempDir, "workload.html");
  await Deno.writeTextFile(htmlPath, options.html);

  try {
    const denoColdWorker = join(workersDir, "cold_lambda_pdf_deno.ts");
    const nodeColdWorker = join(workersDir, "cold_lambda_pdf_node.mjs");
    const chromeColdWorker = join(workersDir, "cold_chromium.ts");
    const playwrightColdWorker = join(workersDir, "cold_playwright.ts");
    const warmLambdaWorker = join(workersDir, "warm_lambda_pdf.ts");
    const warmChromeWorker = join(workersDir, "warm_chromium.ts");
    const warmPlaywrightWorker = join(workersDir, "warm_playwright.ts");

    // 1. Cold starts: lambda-pdf (Deno)
    const denoTotals: number[] = [];
    const denoImports: number[] = [];
    const denoInits: number[] = [];
    const denoRenders: number[] = [];
    let denoPeakPssMb = 0;
    let denoPeakVmHwmMb = 0;

    for (let i = 0; i < coldRuns; i++) {
      const run = await runMonitoredSubprocess([
        Deno.execPath(),
        "run",
        "-A",
        denoColdWorker,
        "--html-file",
        htmlPath,
        "--opts-json",
        optsJson,
        "--media-type",
        mediaType,
      ]);
      if (run.code !== 0) {
        throw new Error(`cold_lambda_pdf_deno failed: ${run.stderr}`);
      }
      const data = parseLastJsonLine<LambdaColdWorkerJson>(
        run.stdout,
        "cold_lambda_pdf_deno",
      );
      denoTotals.push(data.totalMs);
      denoImports.push(data.moduleImportMs);
      denoInits.push(data.wasmInitMs);
      denoRenders.push(data.firstRenderMs);
      denoPeakPssMb = Math.max(denoPeakPssMb, run.peakPssMb);
      denoPeakVmHwmMb = Math.max(denoPeakVmHwmMb, data.vmHwmMb ?? 0);
    }

    // 2. Cold starts: lambda-pdf (Node.js)
    const nodeTotals: number[] = [];
    const nodeImports: number[] = [];
    const nodeInits: number[] = [];
    const nodeRenders: number[] = [];
    let nodePeakPssMb = 0;
    let nodePeakVmHwmMb = 0;

    for (let i = 0; i < coldRuns; i++) {
      const run = await runMonitoredSubprocess([
        "node",
        nodeColdWorker,
        "--html-file",
        htmlPath,
        "--opts-json",
        optsJson,
        "--media-type",
        mediaType,
      ]);
      if (run.code !== 0) {
        throw new Error(`cold_lambda_pdf_node failed: ${run.stderr}`);
      }
      const data = parseLastJsonLine<LambdaColdWorkerJson>(
        run.stdout,
        "cold_lambda_pdf_node",
      );
      nodeTotals.push(data.totalMs);
      nodeImports.push(data.moduleImportMs);
      nodeInits.push(data.wasmInitMs);
      nodeRenders.push(data.firstRenderMs);
      nodePeakPssMb = Math.max(nodePeakPssMb, run.peakPssMb);
      nodePeakVmHwmMb = Math.max(
        nodePeakVmHwmMb,
        data.vmHwmMb ?? data.rssMb ?? 0,
      );
    }

    // 3. Cold starts: Real Puppeteer (pptr.dev) + Chromium
    const chromeTotals: number[] = [];
    const chromeImports: number[] = [];
    const chromeSpawns: number[] = [];
    const chromeInits: number[] = [];
    const chromeRenders: number[] = [];
    let chromePeakPssMb = 0;

    for (let i = 0; i < coldRuns; i++) {
      const run = await runMonitoredSubprocess([
        Deno.execPath(),
        "run",
        "-A",
        chromeColdWorker,
        "--html-file",
        htmlPath,
        "--opts-json",
        optsJson,
        "--chrome-path",
        options.chromiumPath,
        "--media-type",
        mediaType,
      ]);
      if (run.code !== 0) {
        throw new Error(`cold_chromium failed: ${run.stderr}`);
      }
      const data = parseLastJsonLine<BrowserColdWorkerJson>(
        run.stdout,
        "cold_chromium",
      );
      chromeTotals.push(data.totalMs);
      chromeImports.push(data.importMs ?? 0);
      chromeSpawns.push((data.importMs ?? 0) + data.launchMs);
      chromeInits.push(data.newPageMs + data.setContentMs);
      chromeRenders.push(data.pdfMs);
      chromePeakPssMb = Math.max(
        chromePeakPssMb,
        run.peakPssMb,
        data.peakPssMb,
      );
    }

    // 4. Cold starts: Real Playwright (playwright.dev) + Chromium
    const pwTotals: number[] = [];
    const pwImports: number[] = [];
    const pwSpawns: number[] = [];
    const pwInits: number[] = [];
    const pwRenders: number[] = [];
    let pwPeakPssMb = 0;

    for (let i = 0; i < coldRuns; i++) {
      const run = await runMonitoredSubprocess([
        Deno.execPath(),
        "run",
        "-A",
        playwrightColdWorker,
        "--html-file",
        htmlPath,
        "--opts-json",
        optsJson,
        "--chrome-path",
        options.chromiumPath,
        "--media-type",
        mediaType,
      ]);
      if (run.code !== 0) {
        throw new Error(`cold_playwright failed: ${run.stderr}`);
      }
      const data = parseLastJsonLine<BrowserColdWorkerJson>(
        run.stdout,
        "cold_playwright",
      );
      pwTotals.push(data.totalMs);
      pwImports.push(data.importMs ?? 0);
      pwSpawns.push((data.importMs ?? 0) + data.launchMs);
      pwInits.push(data.newPageMs + data.setContentMs);
      pwRenders.push(data.pdfMs);
      pwPeakPssMb = Math.max(
        pwPeakPssMb,
        run.peakPssMb,
        data.peakPssMb,
      );
    }

    const coldStarts: ColdStartBreakdown[] = [
      {
        engine: "lambda-pdf-deno",
        competitorLabel: "@pdfs/lambda-pdf (Deno)",
        stats: computeLatencyStats(denoTotals),
        avgImportMs: average(denoImports),
        avgSpawnMs: average(denoImports),
        avgInitMs: average(denoInits),
        avgFirstRenderMs: average(denoRenders),
        peakPssMb: round2(denoPeakPssMb),
        peakVmHwmMb: round2(denoPeakVmHwmMb),
      },
      {
        engine: "lambda-pdf-node",
        competitorLabel: "@pdfs/lambda-pdf (Node.js)",
        stats: computeLatencyStats(nodeTotals),
        avgImportMs: average(nodeImports),
        avgSpawnMs: average(nodeImports),
        avgInitMs: average(nodeInits),
        avgFirstRenderMs: average(nodeRenders),
        peakPssMb: round2(nodePeakPssMb),
        peakVmHwmMb: round2(nodePeakVmHwmMb),
      },
      {
        engine: "chromium",
        competitorLabel: "Puppeteer (pptr.dev)",
        stats: computeLatencyStats(chromeTotals),
        avgImportMs: average(chromeImports),
        avgSpawnMs: average(chromeSpawns),
        avgInitMs: average(chromeInits),
        avgFirstRenderMs: average(chromeRenders),
        peakPssMb: round2(chromePeakPssMb),
        peakVmHwmMb: round2(chromePeakPssMb),
      },
      {
        engine: "playwright",
        competitorLabel: "Playwright (playwright.dev)",
        stats: computeLatencyStats(pwTotals),
        avgImportMs: average(pwImports),
        avgSpawnMs: average(pwSpawns),
        avgInitMs: average(pwInits),
        avgFirstRenderMs: average(pwRenders),
        peakPssMb: round2(pwPeakPssMb),
        peakVmHwmMb: round2(pwPeakPssMb),
      },
    ];

    // 5. Warm steady-state: lambda-pdf
    const warmLambdaRun = await runMonitoredSubprocess([
      Deno.execPath(),
      "run",
      "-A",
      warmLambdaWorker,
      "--html-file",
      htmlPath,
      "--opts-json",
      optsJson,
      "--iterations",
      String(warmLambdaIterations),
      "--pages",
      String(pages),
      "--media-type",
      mediaType,
    ], { timeoutMs: 120_000 });
    if (warmLambdaRun.code !== 0) {
      throw new Error(`warm_lambda_pdf failed: ${warmLambdaRun.stderr}`);
    }
    const warmLambda = parseLastJsonLine<WarmSteadyStateResult>(
      warmLambdaRun.stdout,
      "warm_lambda_pdf",
    );

    // 6. Warm steady-state: Real Puppeteer (pptr.dev)
    const warmChromeRun = await runMonitoredSubprocess([
      Deno.execPath(),
      "run",
      "-A",
      warmChromeWorker,
      "--html-file",
      htmlPath,
      "--opts-json",
      optsJson,
      "--chrome-path",
      options.chromiumPath,
      "--iterations",
      String(warmChromiumIterations),
      "--pages",
      String(pages),
      "--media-type",
      mediaType,
    ], { timeoutMs: 120_000 });
    if (warmChromeRun.code !== 0) {
      throw new Error(`warm_chromium failed: ${warmChromeRun.stderr}`);
    }
    const warmChrome = parseLastJsonLine<WarmSteadyStateResult>(
      warmChromeRun.stdout,
      "warm_chromium",
    );

    // 7. Warm steady-state: Real Playwright (playwright.dev)
    const warmPlaywrightRun = await runMonitoredSubprocess([
      Deno.execPath(),
      "run",
      "-A",
      warmPlaywrightWorker,
      "--html-file",
      htmlPath,
      "--opts-json",
      optsJson,
      "--chrome-path",
      options.chromiumPath,
      "--iterations",
      String(warmChromiumIterations),
      "--pages",
      String(pages),
      "--media-type",
      mediaType,
    ], { timeoutMs: 120_000 });
    if (warmPlaywrightRun.code !== 0) {
      throw new Error(`warm_playwright failed: ${warmPlaywrightRun.stderr}`);
    }
    const warmPlaywright = parseLastJsonLine<WarmSteadyStateResult>(
      warmPlaywrightRun.stdout,
      "warm_playwright",
    );

    const warmSteadyState: WarmSteadyStateResult[] = [
      warmLambda,
      warmChrome,
      warmPlaywright,
    ];

    // 6. 5-tier AWS Lambda memory simulation (128, 256, 512, 1024, 2048 MB)
    const lambdaTiers: LambdaTierSimulation[] = [];
    for (const tier of LAMBDA_TIERS) {
      // Cap V8's background Wasm compilation threads to match the tier's real
      // Lambda vCPU allocation instead of spawning 16 desktop-host compiler threads.
      const v8CompileTasks = Math.max(1, Math.ceil(tier.vcpuEquivalent));
      const lpTierRun = await runMonitoredSubprocess(
        [
          Deno.execPath(),
          "run",
          "-A",
          `--v8-flags=--wasm-num-compilation-tasks=${v8CompileTasks}`,
          denoColdWorker,
          "--html-file",
          htmlPath,
          "--opts-json",
          optsJson,
          "--media-type",
          mediaType,
        ],
        { memoryLimitMb: tier.memoryMb, timeoutMs: 45_000 },
      );

      const crTierRun = await runMonitoredSubprocess(
        [
          Deno.execPath(),
          "run",
          "-A",
          chromeColdWorker,
          "--html-file",
          htmlPath,
          "--opts-json",
          optsJson,
          "--chrome-path",
          options.chromiumPath,
          "--media-type",
          mediaType,
        ],
        { memoryLimitMb: tier.memoryMb, timeoutMs: 45_000 },
      );

      const lpSurvived = !lpTierRun.oomKilled && lpTierRun.code === 0;
      const crSurvived = !crTierRun.oomKilled && crTierRun.code === 0;

      lambdaTiers.push({
        memoryMb: tier.memoryMb,
        vcpuEquivalent: tier.vcpuEquivalent,
        lambdaPdf: {
          survived: lpSurvived,
          peakPssMb: lpTierRun.peakPssMb,
          totalMs: lpTierRun.wallMs,
          ...(lpSurvived ? {} : {
            failureReason: lpTierRun.oomKilled
              ? `OOM killed: peak PSS ${lpTierRun.peakPssMb} MB > ${tier.memoryMb} MB limit`
              : `Exited with code ${lpTierRun.code}: ${
                lpTierRun.stderr.trim().slice(0, 120)
              }`,
          }),
        },
        chromium: {
          survived: crSurvived,
          peakPssMb: crTierRun.peakPssMb,
          totalMs: crTierRun.wallMs,
          ...(crSurvived ? {} : {
            failureReason: crTierRun.oomKilled
              ? `OOM killed: peak PSS ${crTierRun.peakPssMb} MB > ${tier.memoryMb} MB limit`
              : `Exited with code ${crTierRun.code}: ${
                crTierRun.stderr.trim().slice(0, 120)
              }`,
          }),
        },
      });
    }

    return { coldStarts, warmSteadyState, lambdaTiers };
  } finally {
    await Deno.remove(tempDir, { recursive: true }).catch(() => undefined);
  }
}
