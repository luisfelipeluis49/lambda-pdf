/**
 * Statistical helpers for benchmark latency and memory leak regression analysis.
 */

import type { LatencyStats } from "../schema.ts";

/**
 * Rounds a finite number to 2 decimal places (returns `0` for non-finite input).
 */
export function round2(n: number): number {
  if (!Number.isFinite(n)) {
    return 0;
  }
  return Math.round(n * 100) / 100;
}

function linearPercentile(sorted: readonly number[], p: number): number {
  if (sorted.length === 0) {
    return 0;
  }
  if (sorted.length === 1) {
    return sorted[0];
  }
  const clamped = Math.max(0, Math.min(1, p));
  const pos = (sorted.length - 1) * clamped;
  const lo = Math.floor(pos);
  const hi = Math.ceil(pos);
  if (lo === hi) {
    return sorted[lo];
  }
  return sorted[lo] + (sorted[hi] - sorted[lo]) * (pos - lo);
}

/**
 * Computes summary latency statistics using linear interpolation for
 * `p50`, `p95`, and `p99`.
 */
export function computeLatencyStats(samples: number[]): LatencyStats {
  const valid = samples.filter((v) => Number.isFinite(v));
  if (valid.length === 0) {
    return {
      samples: 0,
      minMs: 0,
      meanMs: 0,
      stddevMs: 0,
      p50Ms: 0,
      p95Ms: 0,
      p99Ms: 0,
      maxMs: 0,
    };
  }

  const sorted = [...valid].sort((a, b) => a - b);
  const count = sorted.length;
  const sum = sorted.reduce((acc, v) => acc + v, 0);
  const mean = sum / count;
  const variance = sorted.reduce((acc, v) => {
    const diff = v - mean;
    return acc + diff * diff;
  }, 0) / count;
  const stddev = Math.sqrt(variance);

  return {
    samples: count,
    minMs: round2(sorted[0]),
    meanMs: round2(mean),
    stddevMs: round2(stddev),
    p50Ms: round2(linearPercentile(sorted, 0.5)),
    p95Ms: round2(linearPercentile(sorted, 0.95)),
    p99Ms: round2(linearPercentile(sorted, 0.99)),
    maxMs: round2(sorted[count - 1]),
  };
}

/**
 * Computes the ordinary least-squares (OLS) linear regression slope `dy/dx`.
 * Used to measure steady-state memory growth in KB/iteration.
 */
export function computeOlsSlope(
  points: ReadonlyArray<{ x: number; y: number }>,
): number {
  const valid = points.filter((pt) =>
    Number.isFinite(pt.x) && Number.isFinite(pt.y)
  );
  if (valid.length < 2) {
    return 0;
  }

  let sumX = 0;
  let sumY = 0;
  for (const pt of valid) {
    sumX += pt.x;
    sumY += pt.y;
  }
  const meanX = sumX / valid.length;
  const meanY = sumY / valid.length;

  let numerator = 0;
  let denominator = 0;
  for (const pt of valid) {
    const dx = pt.x - meanX;
    numerator += dx * (pt.y - meanY);
    denominator += dx * dx;
  }

  if (denominator === 0) {
    return 0;
  }
  return numerator / denominator;
}
