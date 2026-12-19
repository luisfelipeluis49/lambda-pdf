/**
 * Exact AWS Lambda per-1,000,000 PDFs compute + request cost model
 * comparing `@pdfs/lambda-pdf` (`256 MB` / `512 MB`) vs headless Chromium
 * (`1024 MB` / `1769 MB` / `2048 MB`).
 */

import type { CostModelRow, WorkloadComparison } from "./schema.ts";
import { round2 } from "./lib/stats.ts";

// Official AWS Lambda on-demand pricing (us-east-1 reference):
const X86_RATE_USD_PER_GB_SEC = 0.0000166667;
const ARM_RATE_USD_PER_GB_SEC = 0.0000133334;
const REQUEST_USD_PER_1M = 0.2;
const REQUEST_COUNT = 1_000_000;

/**
 * Computes AWS Lambda cost in USD per 1,000,000 invocations at 1 ms billing
 * granularity.
 */
export function computeLambdaCostUsdPer1M(
  memoryMb: number,
  durationMs: number,
  arch: "x86_64" | "arm64",
): number {
  const rate = arch === "arm64"
    ? ARM_RATE_USD_PER_GB_SEC
    : X86_RATE_USD_PER_GB_SEC;
  const billedSec = Math.ceil(Math.max(1, durationMs)) / 1000;
  const gbSeconds = (memoryMb / 1024) * billedSec * REQUEST_COUNT;
  return round2(REQUEST_USD_PER_1M + gbSeconds * rate);
}

/**
 * Builds AWS Lambda cost model rows from measured warm `p50` latencies across
 * workload comparisons.
 */
export function buildCostModel(
  workloads: readonly WorkloadComparison[],
): CostModelRow[] {
  return workloads.map((w) => {
    const lpMs = w.lambdaPdf.warmP50Ms;
    const crMs = w.chromium.warmP50Ms;

    const lambdaPdf256MbX86UsdPer1M = computeLambdaCostUsdPer1M(
      256,
      lpMs,
      "x86_64",
    );
    const lambdaPdf256MbArmUsdPer1M = computeLambdaCostUsdPer1M(
      256,
      lpMs,
      "arm64",
    );
    const lambdaPdf512MbArmUsdPer1M = computeLambdaCostUsdPer1M(
      512,
      lpMs,
      "arm64",
    );
    const chromium1024MbX86UsdPer1M = computeLambdaCostUsdPer1M(
      1024,
      crMs,
      "x86_64",
    );
    const chromium1769MbX86UsdPer1M = computeLambdaCostUsdPer1M(
      1769,
      crMs,
      "x86_64",
    );
    const chromium2048MbX86UsdPer1M = computeLambdaCostUsdPer1M(
      2048,
      crMs,
      "x86_64",
    );

    const savingsPercentVs1769Mb = chromium1769MbX86UsdPer1M > 0
      ? round2(
        (1 - lambdaPdf256MbArmUsdPer1M / chromium1769MbX86UsdPer1M) * 100,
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
    };
  });
}
