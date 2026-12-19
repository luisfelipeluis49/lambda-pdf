/**
 * Shared TypeScript schemas for the Cloud Function Simulation Benchmark,
 * Multi-Tier Complexity Suite, Real-Repo Migration Comparisons, and GitHub Pages site.
 */

import type { PDFOptions } from "../mod.ts";

export interface ComplexityFixture {
  readonly id: string;
  readonly tier: number;
  readonly name: string;
  readonly category: string;
  readonly description: string;
  readonly html: string;
  readonly pdfOptions: PDFOptions;
  readonly expectedMinPages: number;
  readonly expectedMaxPages: number;
  readonly mediaType?: "print" | "screen";
}

export interface LatencyStats {
  readonly samples: number;
  readonly minMs: number;
  readonly meanMs: number;
  readonly stddevMs: number;
  readonly p50Ms: number;
  readonly p95Ms: number;
  readonly p99Ms: number;
  readonly maxMs: number;
}

export interface ColdStartBreakdown {
  readonly engine:
    | "lambda-pdf-deno"
    | "lambda-pdf-node"
    | "chromium"
    | "playwright";
  readonly competitorLabel?: string;
  readonly stats: LatencyStats;
  readonly avgImportMs?: number;
  readonly avgSpawnMs: number;
  readonly avgInitMs: number;
  readonly avgFirstRenderMs: number;
  readonly peakPssMb: number;
  readonly peakVmHwmMb: number;
}

export interface WarmSteadyStateResult {
  readonly engine: "lambda-pdf" | "chromium" | "playwright";
  readonly competitorLabel?: string;
  readonly iterations: number;
  readonly stats: LatencyStats;
  readonly pdfsPerSec: number;
  readonly pagesPerSec: number;
  readonly peakPssMb: number;
  readonly rssSlopeKbPerIter: number;
  readonly heapSlopeKbPerIter: number;
  readonly memorySeriesMb: ReadonlyArray<
    { iter: number; rssMb: number; heapUsedMb: number }
  >;
}

export interface LambdaTierSimulation {
  readonly memoryMb: 128 | 256 | 512 | 1024 | 2048;
  readonly vcpuEquivalent: number;
  readonly lambdaPdf: {
    readonly survived: boolean;
    readonly peakPssMb: number;
    readonly totalMs: number;
    readonly failureReason?: string;
  };
  readonly chromium: {
    readonly survived: boolean;
    readonly peakPssMb: number;
    readonly totalMs: number;
    readonly failureReason?: string;
  };
}

export interface PdfInspectionMetrics {
  readonly bytes: number;
  readonly sizeKb: number;
  readonly pages: number;
  readonly widthPt: number;
  readonly heightPt: number;
  readonly tagged: boolean;
  readonly hasOutline: boolean;
  readonly uriLinkCount: number;
  readonly internalDestCount: number;
  readonly wordCount: number;
}

export interface ComparisonMetrics {
  readonly textJaccard: number;
  readonly textLevenshtein: number;
  readonly visualSsim: number;
  readonly visualRmseSimilarity: number;
  readonly pageCountMatch: boolean;
  readonly previewLambdaPdf: string;
  readonly previewChromium: string;
  readonly previewDiff: string;
}

export interface WorkloadComparison {
  readonly id: string;
  readonly tier?: number;
  readonly name: string;
  readonly category: string;
  readonly description: string;
  readonly lambdaPdf: {
    readonly coldStartMs: number;
    readonly warmP50Ms: number;
    readonly warmP95Ms: number;
    readonly peakPssMb: number;
    readonly pdf: PdfInspectionMetrics;
  };
  readonly chromium: {
    readonly coldStartMs: number;
    readonly warmP50Ms: number;
    readonly warmP95Ms: number;
    readonly peakPssMb: number;
    readonly pdf: PdfInspectionMetrics;
  };
  readonly speedupCold: number;
  readonly speedupWarm: number;
  readonly memoryReductionRatio: number;
  readonly comparison: ComparisonMetrics;
}

export interface PackageSizeAudit {
  readonly lambdaPdfRawWasmMb: number;
  readonly lambdaPdfGzipWasmMb: number;
  readonly lambdaPdfInlineEsmMb: number;
  readonly lambdaPdfJsrTotalMb: number;
  readonly chromiumBinaryDirMb: number;
  readonly sparticuzZipReferenceMb: number;
  readonly sparticuzUnpackedReferenceMb: number;
  readonly awsLambdaZipLimitMb: number;
  readonly awsLambdaUnzippedLimitMb: number;
}

export interface CurrencyRate {
  readonly code: "USD" | "EUR" | "BRL";
  readonly symbol: string;
  readonly locale: string;
  readonly label: string;
  readonly rateFromUsd: number;
  readonly asOf: string;
}

export interface PricingAssumptions {
  readonly awsX86PerGbSecUsd: number;
  readonly awsArm64PerGbSecUsd: number;
  readonly awsRequestsPer1MUsd: number;
  readonly awsIncludesInitBilling: boolean;
  readonly defaultColdStartRatio: number;
  readonly sparticuzBrotliUnpackMs: number;
}

export interface CompetitorSummary {
  readonly id: string;
  readonly name: string;
  readonly url: string;
  readonly category: "serverless-wasm" | "self-hosted-browser" | "managed-saas";
  readonly engine: string;
  readonly measurementSource:
    | "measured"
    | "measured-plus-model"
    | "published-pricing";
  readonly deploymentSizeMb: number | null;
  readonly coldStartMs: number | null;
  readonly warmP50Ms: number | null;
  readonly warmP95Ms: number | null;
  readonly pdfsPerSec: number | null;
  readonly peakPssMb: number | null;
  readonly minLambdaMemoryMb: number | null;
  readonly usdPer1kPdfs: number;
  readonly usdPer1MPdfs: number;
  readonly pricingNotes: string;
  readonly pricingAsOf: string;
}

export interface CostModelRow {
  readonly workloadId: string;
  readonly workloadName: string;
  readonly lambdaPdf256MbX86UsdPer1M: number;
  readonly lambdaPdf256MbArmUsdPer1M: number;
  readonly lambdaPdf512MbArmUsdPer1M: number;
  readonly chromium1024MbX86UsdPer1M: number;
  readonly chromium1769MbX86UsdPer1M: number;
  readonly chromium2048MbX86UsdPer1M: number;
  readonly savingsPercentVs1769Mb: number;
  readonly lambdaPdf256MbArmWithInitUsdPer1M: number;
  readonly puppeteer1769MbX86WithInitUsdPer1M: number;
  readonly puppeteer2048MbSparticuzWithInitUsdPer1M: number;
  readonly browserlessStarterUsdPer1M: number;
  readonly pdfShift1MUsdPer1M: number;
}

export interface CloudflareWorkersTierLatency {
  readonly id: string;
  readonly tier: number;
  readonly name: string;
  readonly pages: number;
  readonly warmMs: number;
  readonly sizeKb: number;
}

export interface CloudflareWorkersBenchmark {
  readonly runtime: string;
  readonly nodejsCompatRequired: boolean;
  readonly workersJsRawKb: number;
  readonly workersJsGzipKb: number;
  readonly wasmRawMb: number;
  readonly wasmGzipMiB: number;
  readonly totalUploadGzipMiB: number;
  readonly freePlanCapMiB: number;
  readonly paidPlanCapMiB: number;
  readonly fitsFreePlan: boolean;
  readonly coldFirstRenderMs: number;
  readonly warmP50Ms: number;
  readonly warmP95Ms: number;
  readonly workersPaidUsdPer1M: number;
  readonly tierLatencies: readonly CloudflareWorkersTierLatency[];
}

export interface BenchmarkReport {
  readonly generatedAt: string;
  readonly version: string;
  readonly environment: {
    readonly os: string;
    readonly arch: string;
    readonly cpuModel: string;
    readonly cpuCores: number;
    readonly denoVersion: string;
    readonly nodeVersion: string;
    readonly puppeteerVersion: string;
    readonly playwrightVersion: string;
    readonly chromiumVersion: string;
    readonly chromiumPath: string;
    readonly resourceMode: "cgroup-v2" | "proc-pss-watchdog";
  };
  readonly currencyRates: readonly CurrencyRate[];
  readonly pricingAssumptions: PricingAssumptions;
  readonly competitors: readonly CompetitorSummary[];
  readonly packageSize: PackageSizeAudit;
  readonly coldStarts: readonly ColdStartBreakdown[];
  readonly warmSteadyState: readonly WarmSteadyStateResult[];
  readonly lambdaTiers: readonly LambdaTierSimulation[];
  readonly complexityWorkloads: readonly WorkloadComparison[];
  readonly cloudflareWorkers: CloudflareWorkersBenchmark;
  readonly costModel: readonly CostModelRow[];
}
