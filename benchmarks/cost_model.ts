/**
 * Audited AWS Lambda per-1,000,000 PDFs compute + request + INIT cold-start
 * cost model, multi-currency reference rates (USD, EUR, BRL), and 7-way
 * competitor comparison (`@pdfs/lambda-pdf`, Puppeteer, Puppeteer +
 * `@sparticuz/chromium`, Playwright, Browserless, PDFShift, DocRaptor).
 */

import type {
  ColdStartBreakdown,
  CompetitorSummary,
  CostModelRow,
  CurrencyRate,
  LambdaTierSimulation,
  PackageSizeAudit,
  PricingAssumptions,
  WarmSteadyStateResult,
  WorkloadComparison,
} from "./schema.ts";
import { round2 } from "./lib/stats.ts";

export const PRICING_AS_OF = "2026-12-19";

export const CURRENCY_RATES: readonly CurrencyRate[] = [
  {
    code: "USD",
    symbol: "$",
    locale: "en-US",
    label: "US Dollar (USD)",
    rateFromUsd: 1.0,
    asOf: PRICING_AS_OF,
  },
  {
    code: "EUR",
    symbol: "€",
    locale: "de-DE",
    label: "Euro (EUR)",
    rateFromUsd: 0.94,
    asOf: PRICING_AS_OF,
  },
  {
    code: "BRL",
    symbol: "R$",
    locale: "pt-BR",
    label: "Real Brasileiro (BRL)",
    rateFromUsd: 5.68,
    asOf: PRICING_AS_OF,
  },
];

// Official AWS Lambda on-demand pricing (us-east-1 reference, INIT duration billed):
export const PRICING_ASSUMPTIONS: PricingAssumptions = {
  awsX86PerGbSecUsd: 0.0000166667,
  awsArm64PerGbSecUsd: 0.0000133334,
  awsRequestsPer1MUsd: 0.2,
  awsIncludesInitBilling: true,
  defaultColdStartRatio: 0.02,
  sparticuzBrotliUnpackMs: 1400,
};

const REQUEST_COUNT = 1_000_000;
const BROWSERLESS_STARTER_USD_PER_1M = 780.0;
const PDFSHIFT_1M_USD_PER_1M = 999.0;
const DOCRAPTOR_SILVER_USD_PER_1M = 25000.0;

function round5(value: number): number {
  return Math.round(value * 100_000) / 100_000;
}

/**
 * Computes pure warm-path AWS Lambda cost in USD per 1,000,000 invocations at
 * 1 ms billing granularity.
 */
export function computeLambdaCostUsdPer1M(
  memoryMb: number,
  durationMs: number,
  arch: "x86_64" | "arm64",
): number {
  const rate = arch === "arm64"
    ? PRICING_ASSUMPTIONS.awsArm64PerGbSecUsd
    : PRICING_ASSUMPTIONS.awsX86PerGbSecUsd;
  const billedSec = Math.ceil(Math.max(1, durationMs)) / 1000;
  const gbSeconds = (memoryMb / 1024) * billedSec * REQUEST_COUNT;
  return round2(PRICING_ASSUMPTIONS.awsRequestsPer1MUsd + gbSeconds * rate);
}

/**
 * Computes realistic AWS Lambda cost in USD per 1,000,000 invocations including
 * mandatory AWS Lambda INIT cold-start billing (blended `(1 - coldRatio)` warm
 * invokes + `coldRatio` cold INIT+INVOKE runs, each ceiled to 1 ms).
 */
export function computeLambdaCostWithInitUsdPer1M(
  memoryMb: number,
  warmMs: number,
  coldMs: number,
  arch: "x86_64" | "arm64",
  coldRatio = PRICING_ASSUMPTIONS.defaultColdStartRatio,
): number {
  const clampedRatio = Math.min(1, Math.max(0, coldRatio));
  const rate = arch === "arm64"
    ? PRICING_ASSUMPTIONS.awsArm64PerGbSecUsd
    : PRICING_ASSUMPTIONS.awsX86PerGbSecUsd;
  const billedWarmSec = Math.ceil(Math.max(1, warmMs)) / 1000;
  const billedColdSec = Math.ceil(Math.max(1, coldMs)) / 1000;
  const blendedSec = (1 - clampedRatio) * billedWarmSec +
    clampedRatio * billedColdSec;
  const gbSeconds = (memoryMb / 1024) * blendedSec * REQUEST_COUNT;
  return round2(PRICING_ASSUMPTIONS.awsRequestsPer1MUsd + gbSeconds * rate);
}

/**
 * Builds AWS Lambda cost model rows (both pure-warm and realistic INIT-inclusive
 * blended 98% warm + 2% cold, plus managed SaaS references) across all workloads.
 */
export function buildCostModel(
  workloads: readonly WorkloadComparison[],
): CostModelRow[] {
  return workloads.map((w) => {
    const lpWarmMs = w.lambdaPdf.warmP50Ms;
    const lpColdMs = w.lambdaPdf.coldStartMs;
    const crWarmMs = w.chromium.warmP50Ms;
    const crColdMs = w.chromium.coldStartMs;

    const lambdaPdf256MbX86UsdPer1M = computeLambdaCostUsdPer1M(
      256,
      lpWarmMs,
      "x86_64",
    );
    const lambdaPdf256MbArmUsdPer1M = computeLambdaCostUsdPer1M(
      256,
      lpWarmMs,
      "arm64",
    );
    const lambdaPdf512MbArmUsdPer1M = computeLambdaCostUsdPer1M(
      512,
      lpWarmMs,
      "arm64",
    );
    const chromium1024MbX86UsdPer1M = computeLambdaCostUsdPer1M(
      1024,
      crWarmMs,
      "x86_64",
    );
    const chromium1769MbX86UsdPer1M = computeLambdaCostUsdPer1M(
      1769,
      crWarmMs,
      "x86_64",
    );
    const chromium2048MbX86UsdPer1M = computeLambdaCostUsdPer1M(
      2048,
      crWarmMs,
      "x86_64",
    );

    const lambdaPdf256MbArmWithInitUsdPer1M = computeLambdaCostWithInitUsdPer1M(
      256,
      lpWarmMs,
      lpColdMs,
      "arm64",
    );
    const puppeteer1769MbX86WithInitUsdPer1M =
      computeLambdaCostWithInitUsdPer1M(
        1769,
        crWarmMs,
        crColdMs,
        "x86_64",
      );
    const puppeteer2048MbSparticuzWithInitUsdPer1M =
      computeLambdaCostWithInitUsdPer1M(
        2048,
        crWarmMs,
        crColdMs + PRICING_ASSUMPTIONS.sparticuzBrotliUnpackMs,
        "x86_64",
      );

    const savingsPercentVs1769Mb = puppeteer1769MbX86WithInitUsdPer1M > 0
      ? round2(
        (1 -
          lambdaPdf256MbArmWithInitUsdPer1M /
            puppeteer1769MbX86WithInitUsdPer1M) * 100,
      )
      : 0;

    return {
      workloadId: w.id,
      workloadName: w.name,
      lambdaPdf256MbX86UsdPer1M,
      lambdaPdf256MbArmUsdPer1M,
      lambdaPdf512MbArmUsdPer1M,
      chromium1024MbX86UsdPer1M,
      chromium1769MbX86UsdPer1M,
      chromium2048MbX86UsdPer1M,
      savingsPercentVs1769Mb,
      lambdaPdf256MbArmWithInitUsdPer1M,
      puppeteer1769MbX86WithInitUsdPer1M,
      puppeteer2048MbSparticuzWithInitUsdPer1M,
      browserlessStarterUsdPer1M: BROWSERLESS_STARTER_USD_PER_1M,
      pdfShift1MUsdPer1M: PDFSHIFT_1M_USD_PER_1M,
    };
  });
}

/**
 * Builds the 7-competitor side-by-side summary on the canonical Business
 * Invoice serverless workload.
 */
export function buildCompetitorSummary(params: {
  readonly packageSize: PackageSizeAudit;
  readonly coldStarts: readonly ColdStartBreakdown[];
  readonly warmSteadyState: readonly WarmSteadyStateResult[];
  readonly lambdaTiers: readonly LambdaTierSimulation[];
  readonly puppeteerVersion: string;
  readonly playwrightVersion: string;
}): CompetitorSummary[] {
  const {
    packageSize,
    coldStarts,
    warmSteadyState,
    lambdaTiers,
    puppeteerVersion,
    playwrightVersion,
  } = params;

  const lpCold = coldStarts.find((c) => c.engine === "lambda-pdf-deno");
  const pptrCold = coldStarts.find((c) => c.engine === "chromium");
  const pwCold = coldStarts.find((c) => c.engine === "playwright");

  const lpWarm = warmSteadyState.find((w) => w.engine === "lambda-pdf");
  const pptrWarm = warmSteadyState.find((w) => w.engine === "chromium");
  const pwWarm = warmSteadyState.find((w) => w.engine === "playwright");

  const minLpMem = lambdaTiers.find((t) => t.lambdaPdf.survived)?.memoryMb ??
    128;
  const minChromeMem = lambdaTiers.find((t) => t.chromium.survived)?.memoryMb ??
    512;

  const lpColdMs = lpCold?.stats.p50Ms ?? 1;
  const lpWarmP50 = lpWarm?.stats.p50Ms ?? 1;
  const lpUsdPer1M = computeLambdaCostWithInitUsdPer1M(
    256,
    lpWarmP50,
    lpColdMs,
    "arm64",
  );

  const pptrColdMs = pptrCold?.stats.p50Ms ?? 1;
  const pptrWarmP50 = pptrWarm?.stats.p50Ms ?? 1;
  const pptrUsdPer1M = computeLambdaCostWithInitUsdPer1M(
    1769,
    pptrWarmP50,
    pptrColdMs,
    "x86_64",
  );

  const sparticuzColdMs = round2(
    pptrColdMs + PRICING_ASSUMPTIONS.sparticuzBrotliUnpackMs,
  );
  const sparticuzUsdPer1M = computeLambdaCostWithInitUsdPer1M(
    2048,
    pptrWarmP50,
    sparticuzColdMs,
    "x86_64",
  );

  const pwColdMs = pwCold?.stats.p50Ms ?? 1;
  const pwWarmP50 = pwWarm?.stats.p50Ms ?? 1;
  const pwUsdPer1M = computeLambdaCostWithInitUsdPer1M(
    1769,
    pwWarmP50,
    pwColdMs,
    "x86_64",
  );

  return [
    {
      id: "lambda-pdf",
      name: "@pdfs/lambda-pdf",
      url: "https://jsr.io/@pdfs/lambda-pdf",
      category: "serverless-wasm",
      engine: "Rust + Skia Wasm",
      measurementSource: "measured",
      deploymentSizeMb: packageSize.lambdaPdfInlineEsmMb,
      coldStartMs: lpColdMs,
      warmP50Ms: lpWarmP50,
      warmP95Ms: lpWarm?.stats.p95Ms ?? null,
      pdfsPerSec: lpWarm?.pdfsPerSec ?? null,
      peakPssMb: round2(
        Math.max(lpCold?.peakPssMb ?? 0, lpWarm?.peakPssMb ?? 0),
      ),
      minLambdaMemoryMb: minLpMem,
      usdPer1kPdfs: round5(lpUsdPer1M / 1000),
      usdPer1MPdfs: lpUsdPer1M,
      pricingNotes:
        "AWS Lambda 256 MB arm64, 98% warm + 2% cold (INIT billed), + $0.20/1M requests.",
      pricingAsOf: PRICING_AS_OF,
    },
    {
      id: "puppeteer",
      name: "Puppeteer (pptr.dev)",
      url: "https://pptr.dev/",
      category: "self-hosted-browser",
      engine: `puppeteer-core@${puppeteerVersion} + Chromium (Container Image)`,
      measurementSource: "measured",
      deploymentSizeMb: packageSize.chromiumBinaryDirMb,
      coldStartMs: pptrColdMs,
      warmP50Ms: pptrWarmP50,
      warmP95Ms: pptrWarm?.stats.p95Ms ?? null,
      pdfsPerSec: pptrWarm?.pdfsPerSec ?? null,
      peakPssMb: round2(
        Math.max(pptrCold?.peakPssMb ?? 0, pptrWarm?.peakPssMb ?? 0),
      ),
      minLambdaMemoryMb: minChromeMem,
      usdPer1kPdfs: round5(pptrUsdPer1M / 1000),
      usdPer1MPdfs: pptrUsdPer1M,
      pricingNotes:
        "AWS Lambda 1769 MB x86_64 (1 full vCPU), 98% warm + 2% cold (INIT billed).",
      pricingAsOf: PRICING_AS_OF,
    },
    {
      id: "puppeteer-sparticuz",
      name: "Puppeteer + @sparticuz/chromium",
      url: "https://github.com/Sparticuz/chromium",
      category: "self-hosted-browser",
      engine:
        `puppeteer-core@${puppeteerVersion} + @sparticuz/chromium (ZIP/Layer)`,
      measurementSource: "measured-plus-model",
      deploymentSizeMb: packageSize.sparticuzZipReferenceMb,
      coldStartMs: sparticuzColdMs,
      warmP50Ms: pptrWarmP50,
      warmP95Ms: pptrWarm?.stats.p95Ms ?? null,
      pdfsPerSec: pptrWarm?.pdfsPerSec ?? null,
      peakPssMb: round2(
        Math.max(pptrCold?.peakPssMb ?? 0, pptrWarm?.peakPssMb ?? 0),
      ),
      minLambdaMemoryMb: Math.max(minChromeMem, 1024),
      usdPer1kPdfs: round5(sparticuzUsdPer1M / 1000),
      usdPer1MPdfs: sparticuzUsdPer1M,
      pricingNotes:
        "AWS Lambda 2048 MB x86_64, 98% warm + 2% cold including +1400 ms brotli /tmp unpack.",
      pricingAsOf: PRICING_AS_OF,
    },
    {
      id: "playwright",
      name: "Playwright (playwright.dev)",
      url: "https://playwright.dev/",
      category: "self-hosted-browser",
      engine: `playwright-core@${playwrightVersion} + Chromium`,
      measurementSource: "measured",
      deploymentSizeMb: packageSize.chromiumBinaryDirMb,
      coldStartMs: pwColdMs,
      warmP50Ms: pwWarmP50,
      warmP95Ms: pwWarm?.stats.p95Ms ?? null,
      pdfsPerSec: pwWarm?.pdfsPerSec ?? null,
      peakPssMb: round2(
        Math.max(pwCold?.peakPssMb ?? 0, pwWarm?.peakPssMb ?? 0),
      ),
      minLambdaMemoryMb: minChromeMem,
      usdPer1kPdfs: round5(pwUsdPer1M / 1000),
      usdPer1MPdfs: pwUsdPer1M,
      pricingNotes:
        "AWS Lambda 1769 MB x86_64 (1 full vCPU), 98% warm + 2% cold (INIT billed).",
      pricingAsOf: PRICING_AS_OF,
    },
    {
      id: "browserless",
      name: "Browserless",
      url: "https://www.browserless.io/pricing",
      category: "managed-saas",
      engine: "Hosted Chrome API",
      measurementSource: "published-pricing",
      deploymentSizeMb: null,
      coldStartMs: null,
      warmP50Ms: null,
      warmP95Ms: null,
      pdfsPerSec: null,
      peakPssMb: null,
      minLambdaMemoryMb: null,
      usdPer1kPdfs: 0.78,
      usdPer1MPdfs: BROWSERLESS_STARTER_USD_PER_1M,
      pricingNotes:
        "Published Dec 2026 pricing: $0.78/1k Starter plan ($1.25/1k Prototyping).",
      pricingAsOf: PRICING_AS_OF,
    },
    {
      id: "pdfshift",
      name: "PDFShift",
      url: "https://pdfshift.io/pricing",
      category: "managed-saas",
      engine: "Hosted Chromium API",
      measurementSource: "published-pricing",
      deploymentSizeMb: null,
      coldStartMs: null,
      warmP50Ms: null,
      warmP95Ms: null,
      pdfsPerSec: null,
      peakPssMb: null,
      minLambdaMemoryMb: null,
      usdPer1kPdfs: 1.0,
      usdPer1MPdfs: PDFSHIFT_1M_USD_PER_1M,
      pricingNotes:
        "Published Dec 2026 pricing: $999/1M ($1.00/1k) 1M plan; $2.98/1k 50k; $9.60/1k Boost.",
      pricingAsOf: PRICING_AS_OF,
    },
    {
      id: "docraptor",
      name: "DocRaptor",
      url: "https://docraptor.com/pricing",
      category: "managed-saas",
      engine: "Hosted Prince XML API",
      measurementSource: "published-pricing",
      deploymentSizeMb: null,
      coldStartMs: null,
      warmP50Ms: null,
      warmP95Ms: null,
      pdfsPerSec: null,
      peakPssMb: null,
      minLambdaMemoryMb: null,
      usdPer1kPdfs: 25.0,
      usdPer1MPdfs: DOCRAPTOR_SILVER_USD_PER_1M,
      pricingNotes:
        "Published Dec 2026 pricing: $25.00/1k Silver plan ($29.80/1k Max).",
      pricingAsOf: PRICING_AS_OF,
    },
  ];
}
