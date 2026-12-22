/**
 * Real Cloudflare Workers (`workerd` via Miniflare + esbuild) benchmark module.
 *
 * Bundles `workers.ts` with `esbuild` (`platform: "browser"`, ZERO `nodejs_compat`),
 * reports its size, and measures live cold & warm PDF rendering inside official `workerd`.
 */

import { build } from "npm:esbuild@0.25";
import { Miniflare } from "npm:miniflare@3";
import { gzipSync } from "node:zlib";
import { COMPLEXITY_FIXTURES } from "./fixtures/index.ts";
import type { CloudflareWorkersBenchmark } from "./schema.ts";
import { computeLatencyStats, round2 } from "./lib/stats.ts";

// Official Cloudflare Workers Paid Plan incremental usage pricing:
// $0.30 per 1M requests + $0.02 per 1M CPU milliseconds (beyond monthly base allowance).
const CF_REQUESTS_PER_1M_USD = 0.3;
const CF_CPU_MS_PER_1M_USD = 0.02;

function round3(n: number): number {
  return Math.round(n * 1000) / 1000;
}

export async function runCloudflareWorkersBench(): Promise<
  CloudflareWorkersBenchmark
> {
  const bundled = await build({
    entryPoints: ["workers.ts"],
    bundle: true,
    format: "esm",
    platform: "browser",
    minify: true,
    write: false,
    target: "es2022",
  });
  const workersJs = bundled.outputFiles[0].text;
  const workersJsBytes = new TextEncoder().encode(workersJs);
  const workersJsGz = gzipSync(workersJsBytes, { level: 9 }).byteLength;
  const wasmBytes = await Deno.readFile("_wasm/lambda_pdf_wasm.wasm");
  const wasmGz = gzipSync(wasmBytes, { level: 9 }).byteLength;
  const totalGz = workersJsGz + wasmGz;

  const workerScript = `
import wasm from "./lambda_pdf_wasm.wasm";
import { init, pdf } from "./workers_bundle.mjs";

init(wasm);

export default {
  async fetch(request) {
    const body = await request.json();
    const t0 = performance.now();
    const bytes = await pdf(body.html, body.options);
    const ms = performance.now() - t0;
    return new Response(bytes, {
      headers: {
        "content-type": "application/pdf",
        "x-render-ms": ms.toFixed(2),
      },
    });
  },
};
`;

  const mf = new Miniflare({
    compatibilityDate: "2025-07-01",
    compatibilityFlags: [],
    modules: [
      { type: "ESModule", path: "worker.mjs", contents: workerScript },
      { type: "ESModule", path: "workers_bundle.mjs", contents: workersJs },
      {
        type: "CompiledWasm",
        path: "lambda_pdf_wasm.wasm",
        contents: wasmBytes,
      },
    ],
  });

  try {
    const t2 = COMPLEXITY_FIXTURES[1];

    // 1. Cold first render on canonical Tier 2 Business Invoice inside workerd
    const coldRes = await mf.dispatchFetch("http://worker.local/", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ html: t2.html, options: t2.pdfOptions }),
    });
    if (coldRes.status !== 200) {
      throw new Error(`workerd cold render failed: ${await coldRes.text()}`);
    }
    await coldRes.arrayBuffer();
    const coldFirstRenderMs = round2(
      Number(coldRes.headers.get("x-render-ms") ?? "0"),
    );

    // 2. Warm steady-state loop (12 iterations, after 2 warmup) on Tier 2 inside workerd
    for (let i = 0; i < 2; i++) {
      const r = await mf.dispatchFetch("http://worker.local/", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ html: t2.html, options: t2.pdfOptions }),
      });
      await r.arrayBuffer();
    }
    const warmSamples: number[] = [];
    for (let i = 0; i < 12; i++) {
      const r = await mf.dispatchFetch("http://worker.local/", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ html: t2.html, options: t2.pdfOptions }),
      });
      if (r.status !== 200) {
        throw new Error(`workerd warm iter ${i} failed`);
      }
      await r.arrayBuffer();
      warmSamples.push(Number(r.headers.get("x-render-ms") ?? "0"));
    }
    const warmStats = computeLatencyStats(warmSamples);

    // 3. Representative complexity tiers inside workerd (Tier 1, 2, 4, 6)
    const tierLatencies: Array<{
      id: string;
      tier: number;
      name: string;
      pages: number;
      warmMs: number;
      sizeKb: number;
    }> = [];
    const tierIndices = [0, 1, 3, 5];
    const pageEstimates = [1, 1, 8, 52];
    for (let k = 0; k < tierIndices.length; k++) {
      const fx = COMPLEXITY_FIXTURES[tierIndices[k]];
      const runs: number[] = [];
      let lastSize = 0;
      for (let r = 0; r < 3; r++) {
        const res = await mf.dispatchFetch("http://worker.local/", {
          method: "POST",
          headers: { "content-type": "application/json" },
          body: JSON.stringify({ html: fx.html, options: fx.pdfOptions }),
        });
        if (res.status !== 200) {
          throw new Error(`workerd ${fx.id} failed`);
        }
        const buf = await res.arrayBuffer();
        lastSize = buf.byteLength;
        runs.push(Number(res.headers.get("x-render-ms") ?? "0"));
      }
      runs.sort((a, b) => a - b);
      tierLatencies.push({
        id: fx.id,
        tier: fx.tier,
        name: fx.name,
        pages: pageEstimates[k],
        warmMs: round2(runs[1]),
        sizeKb: round2(lastSize / 1024),
      });
    }

    const workersPaidUsdPer1M = round2(
      CF_REQUESTS_PER_1M_USD + warmStats.p50Ms * CF_CPU_MS_PER_1M_USD,
    );

    return {
      runtime: "Cloudflare workerd (Miniflare 3, compatibilityDate 2025-07-01)",
      nodejsCompatRequired: false,
      workersJsRawKb: round2(workersJsBytes.byteLength / 1024),
      workersJsGzipKb: round2(workersJsGz / 1024),
      wasmRawMb: round2(wasmBytes.byteLength / (1024 * 1024)),
      wasmGzipMiB: round3(wasmGz / (1024 * 1024)),
      totalUploadGzipMiB: round3(totalGz / (1024 * 1024)),
      // The website reads these three. Cloudflare has dropped its compressed size limits, so they
      // go with the next website update (see ROADMAP.md).
      freePlanCapMiB: 3,
      paidPlanCapMiB: 10,
      fitsFreePlan: totalGz <= 3 * 1024 * 1024,
      coldFirstRenderMs,
      warmP50Ms: warmStats.p50Ms,
      warmP95Ms: warmStats.p95Ms,
      workersPaidUsdPer1M,
      tierLatencies,
    };
  } finally {
    await mf.dispose();
  }
}
