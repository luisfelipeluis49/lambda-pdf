#!/usr/bin/env -S deno run -A
/**
 * Cloudflare Workers edge benchmark runner for `@pdfs/lambda-pdf`.
 *
 * Modes:
 *   1. Local `workerd` verification (`--local`):
 *      Bundles the exact `benchmarks/cloud/cloudflare-workers/src/index.ts`
 *      Worker with `esbuild` (`platform: "browser"`, ZERO `nodejs_compat`),
 *      checks its size against Cloudflare's 64 MiB (uncompressed) limit,
 *      and benchmarks both full (`_wasm/lambda_pdf_wasm.wasm`) and lite
 *      (`_wasm/lambda_pdf_wasm_lite.wasm`) builds inside real Cloudflare
 *      `workerd` via `miniflare@3` across Tiers 1, 2, 4, and 6.
 *
 *   2. Live edge benchmark (`--url https://your-worker.workers.dev --runs 20`):
 *      Invokes the deployed Worker's `/health`, `/bench?tier=...`, and `/render`
 *      endpoints and aggregates cold/warm edge `renderMs`, end-to-end RTT, and
 *      Cloudflare PoP (`colo`) distribution into a structured JSON report.
 */

// deno-lint-ignore no-import-prefix
import { build, type Plugin, stop } from "npm:esbuild@0.25";
// deno-lint-ignore no-import-prefix
import { Miniflare } from "npm:miniflare@3";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { gzipSync } from "node:zlib";
import { computeLatencyStats, round2 } from "../../lib/stats.ts";

export type BenchmarkTier = "tier1" | "tier2" | "tier4" | "tier6";

const DEFAULT_TIERS: readonly BenchmarkTier[] = [
  "tier1",
  "tier2",
  "tier4",
  "tier6",
];

/** Worker size limit on the Free and Paid plans, uncompressed. */
const CF_MAX_BYTES = 64 * 1024 * 1024;

function round3(n: number): number {
  return Number.isFinite(n) ? Math.round(n * 1000) / 1000 : 0;
}

interface ParsedArgs {
  readonly local: boolean;
  readonly url: string | null;
  readonly runs: number;
  readonly tiers: BenchmarkTier[];
  readonly outPath: string | null;
}

function parseTiers(raw: string): BenchmarkTier[] {
  const valid = new Set<string>(DEFAULT_TIERS);
  const parsed = raw
    .split(",")
    .map((s) => s.trim())
    .filter((s) => s.length > 0);
  if (parsed.length === 0) {
    return [...DEFAULT_TIERS];
  }
  for (const t of parsed) {
    if (!valid.has(t)) {
      throw new Error(
        `Unknown tier "${t}". Expected one of: ${DEFAULT_TIERS.join(", ")}.`,
      );
    }
  }
  return parsed as BenchmarkTier[];
}

function parseCliArgs(argv: readonly string[]): ParsedArgs {
  let local = false;
  let url: string | null = null;
  let runs: number | null = null;
  let tiers: BenchmarkTier[] = [...DEFAULT_TIERS];
  let outPath: string | null = null;

  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--local") {
      local = true;
    } else if (arg === "--url" && argv[i + 1]) {
      url = argv[++i].replace(/\/+$/, "");
    } else if (arg === "--runs" && argv[i + 1]) {
      runs = Number.parseInt(argv[++i], 10);
    } else if (arg === "--tiers" && argv[i + 1]) {
      tiers = parseTiers(argv[++i]);
    } else if (arg === "--out" && argv[i + 1]) {
      outPath = argv[++i];
    } else if (arg === "--help" || arg === "-h") {
      console.log(
        `Usage:
  deno run -A benchmarks/cloud/cloudflare-workers/run_cf_bench.ts --local [--runs 5] [--tiers tier1,tier2,tier4,tier6] [--out <path>]
  deno run -A benchmarks/cloud/cloudflare-workers/run_cf_bench.ts --url https://your-worker.workers.dev [--runs 20] [--tiers tier1,tier2,tier4,tier6] [--out <path>]`,
      );
      Deno.exit(0);
    } else {
      throw new Error(`Unknown argument: ${arg}`);
    }
  }

  return {
    local,
    url,
    runs: runs && Number.isFinite(runs) && runs > 0 ? runs : (local ? 5 : 20),
    tiers,
    outPath,
  };
}

async function fileExists(path: string): Promise<boolean> {
  try {
    const stat = await Deno.stat(path);
    return stat.isFile;
  } catch {
    return false;
  }
}

interface BenchJsonResponse {
  readonly ok: boolean;
  readonly cold: boolean;
  readonly tier: string;
  readonly renderMs: number;
  readonly pdfBytes: number;
  readonly invocations: number;
  readonly colo: string;
  readonly error?: string;
}

function createWorkersResolvePlugin(
  repoRoot: string,
  wasmModuleSpecifier: string,
): Plugin {
  const workersEntrypoint = join(repoRoot, "workers.ts");
  return {
    name: "lambda-pdf-workers-local-resolve",
    setup(buildApi) {
      buildApi.onResolve({ filter: /^@pdfs\/lambda-pdf\/workers$/ }, () => ({
        path: workersEntrypoint,
      }));
      buildApi.onResolve(
        { filter: /^@pdfs\/lambda-pdf\/wasm(?:-lite)?(?:\.wasm)?$/ },
        () => ({
          path: wasmModuleSpecifier,
          external: true,
        }),
      );
    },
  };
}

async function benchmarkLocalVariant(
  label: "full" | "lite",
  workerEntryPath: string,
  repoRoot: string,
  wasmFilePath: string,
  wasmModuleFileName: string,
  tiers: readonly BenchmarkTier[],
  warmRuns: number,
): Promise<Record<string, unknown>> {
  const bundled = await build({
    entryPoints: [workerEntryPath],
    bundle: true,
    format: "esm",
    platform: "browser",
    minify: true,
    write: false,
    target: "es2022",
    plugins: [
      createWorkersResolvePlugin(repoRoot, `./${wasmModuleFileName}`),
    ],
  });
  const workerJs = bundled.outputFiles[0].text;
  const workerJsBytes = new TextEncoder().encode(workerJs);
  const workerJsGz = gzipSync(workerJsBytes, { level: 9 }).byteLength;

  const wasmBytes = await Deno.readFile(wasmFilePath);
  const wasmGz = gzipSync(wasmBytes, { level: 9 }).byteLength;
  const totalGz = workerJsGz + wasmGz;
  const totalBytes = workerJsBytes.byteLength + wasmBytes.byteLength;
  const fitsFreePlan = totalBytes <= CF_MAX_BYTES;

  if (!fitsFreePlan) {
    throw new Error(
      `Cloudflare Workers (${label}) bundle of ${
        round3(totalBytes / (1024 * 1024))
      } MiB exceeds the 64 MiB limit.`,
    );
  }

  console.log(
    `\n--- workerd variant: ${label} (ZERO nodejs_compat) ---\n` +
      `  Bundle: JS ${(workerJsGz / 1024).toFixed(1)} KB gz + Wasm ${
        round3(wasmGz / (1024 * 1024))
      } MiB gz = ${round3(totalGz / (1024 * 1024))} MiB gz (${
        round3(totalBytes / (1024 * 1024))
      } MiB uncompressed, limit 64 MiB)`,
  );

  const createIsolate = (): Miniflare =>
    new Miniflare({
      compatibilityDate: "2025-07-01",
      compatibilityFlags: [],
      modules: [
        { type: "ESModule", path: "worker.mjs", contents: workerJs },
        {
          type: "CompiledWasm",
          path: wasmModuleFileName,
          contents: wasmBytes,
        },
      ],
    });

  const tierReports: Record<string, unknown> = {};

  // Verify /health and POST /render on a fresh isolate first.
  const smokeMf = createIsolate();
  let renderSmokeMs = 0;
  let renderSmokeBytes = 0;
  try {
    const healthRes = await smokeMf.dispatchFetch(
      "http://worker.local/health",
    );
    if (healthRes.status !== 200) {
      throw new Error(`/health failed with status ${healthRes.status}`);
    }
    const health = (await healthRes.json()) as {
      ok: boolean;
      cold: boolean;
      colo: string;
    };
    if (!health.ok || !health.cold) {
      throw new Error(`Unexpected /health payload: ${JSON.stringify(health)}`);
    }

    const renderRes = await smokeMf.dispatchFetch(
      "http://worker.local/render",
      {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
          html:
            "<h1>Cloudflare Workers /render</h1><p>Zero Chromium, zero nodejs_compat.</p>",
          options: { format: "A4", printBackground: true },
        }),
      },
    );
    if (renderRes.status !== 200) {
      throw new Error(
        `/render failed (${renderRes.status}): ${await renderRes.text()}`,
      );
    }
    const pdfBuf = new Uint8Array(await renderRes.arrayBuffer());
    const header = new TextDecoder().decode(pdfBuf.subarray(0, 5));
    if (header !== "%PDF-") {
      throw new Error(`/render returned invalid PDF header: ${header}`);
    }
    renderSmokeMs = round2(Number(renderRes.headers.get("x-render-ms") ?? "0"));
    renderSmokeBytes = pdfBuf.byteLength;
    const coloHeader = renderRes.headers.get("x-cf-colo");
    if (!coloHeader) {
      throw new Error("/render response missing x-cf-colo header");
    }
  } finally {
    await smokeMf.dispose();
  }

  // Measure cold + warm p50/p95 per tier (fresh isolate per tier for clean cold start).
  for (const tier of tiers) {
    const mf = createIsolate();
    try {
      const coldRes = await mf.dispatchFetch(
        `http://worker.local/bench?tier=${tier}`,
      );
      if (coldRes.status !== 200) {
        throw new Error(
          `workerd ${label} ${tier} cold failed (${coldRes.status}): ${await coldRes
            .text()}`,
        );
      }
      const coldJson = (await coldRes.json()) as BenchJsonResponse;
      if (!coldJson.ok || !coldJson.cold) {
        throw new Error(
          `Expected cold=true on first request for ${tier}: ${
            JSON.stringify(coldJson)
          }`,
        );
      }

      const warmSamples: number[] = [];
      let pdfBytes = coldJson.pdfBytes;
      for (let i = 0; i < warmRuns; i++) {
        const res = await mf.dispatchFetch(
          `http://worker.local/bench?tier=${tier}`,
        );
        if (res.status !== 200) {
          throw new Error(
            `workerd ${label} ${tier} warm #${i} failed (${res.status})`,
          );
        }
        const data = (await res.json()) as BenchJsonResponse;
        if (!data.ok || data.cold) {
          throw new Error(
            `Expected cold=false on warm request for ${tier}: ${
              JSON.stringify(data)
            }`,
          );
        }
        pdfBytes = data.pdfBytes;
        warmSamples.push(data.renderMs);
      }

      const warmStats = computeLatencyStats(warmSamples);
      tierReports[tier] = {
        coldRenderMs: coldJson.renderMs,
        warmRenderMs: warmStats,
        pdfBytes,
      };
      console.log(
        `  [${tier}] cold=${coldJson.renderMs} ms | warm p50=${warmStats.p50Ms} ms p95=${warmStats.p95Ms} ms | pdf=${
          (pdfBytes / 1024).toFixed(1)
        } KB`,
      );
    } finally {
      await mf.dispose();
    }
  }

  return {
    variant: label,
    wasmFile: wasmModuleFileName,
    nodejsCompatRequired: false,
    workerJsRawKb: round2(workerJsBytes.byteLength / 1024),
    workerJsGzipKb: round2(workerJsGz / 1024),
    wasmRawMb: round2(wasmBytes.byteLength / (1024 * 1024)),
    wasmGzipMiB: round3(wasmGz / (1024 * 1024)),
    totalUploadGzipMiB: round3(totalGz / (1024 * 1024)),
    freePlanCapMiB: 3,
    fitsFreePlan,
    renderEndpointSmoke: {
      coldRenderMs: renderSmokeMs,
      pdfBytes: renderSmokeBytes,
    },
    tiers: tierReports,
  };
}

async function runLocalBenchmark(args: ParsedArgs): Promise<void> {
  const here = dirname(fileURLToPath(import.meta.url));
  const repoRoot = join(here, "..", "..", "..");
  const workerEntryPath = join(here, "src", "index.ts");
  const fullWasmPath = join(repoRoot, "_wasm", "lambda_pdf_wasm.wasm");
  const liteWasmPath = join(repoRoot, "_wasm", "lambda_pdf_wasm_lite.wasm");
  const outPath = args.outPath ??
    join(repoRoot, "benchmarks", ".tmp", "cloudflare-workers-local.json");

  if (!(await fileExists(fullWasmPath))) {
    throw new Error(
      `Missing ${fullWasmPath}. Run \`deno task build\` first.`,
    );
  }

  console.log("=== Cloudflare Workers Local workerd Benchmark ===");
  console.log(
    `  Entrypoint: ${workerEntryPath}\n  Tiers: ${
      args.tiers.join(", ")
    } | Warm runs/tier: ${args.runs}`,
  );

  try {
    const variants: Record<string, unknown> = {};
    variants.full = await benchmarkLocalVariant(
      "full",
      workerEntryPath,
      repoRoot,
      fullWasmPath,
      "lambda_pdf_wasm.wasm",
      args.tiers,
      args.runs,
    );

    if (await fileExists(liteWasmPath)) {
      variants.lite = await benchmarkLocalVariant(
        "lite",
        workerEntryPath,
        repoRoot,
        liteWasmPath,
        "lambda_pdf_wasm_lite.wasm",
        args.tiers,
        args.runs,
      );
    } else {
      console.log(
        "\n  (Skipping wasm-lite variant: _wasm/lambda_pdf_wasm_lite.wasm not found; run `deno task build:lite` to include it.)",
      );
    }

    const report = {
      mode: "local-workerd",
      timestamp: new Date().toISOString(),
      runtime:
        "Cloudflare workerd (Miniflare 3, compatibility_date 2025-07-01)",
      nodejsCompatRequired: false,
      warmRunsPerTier: args.runs,
      variants,
    };

    await Deno.mkdir(dirname(outPath), { recursive: true });
    await Deno.writeTextFile(outPath, `${JSON.stringify(report, null, 2)}\n`);
    console.log(`\nLocal Cloudflare Workers report written to ${outPath}`);
  } finally {
    await stop();
  }
}

async function runLiveEdgeBenchmark(args: ParsedArgs): Promise<void> {
  if (!args.url) {
    throw new Error(
      "Missing mode. Pass `--local` for local workerd benchmarking or `--url https://your-worker.workers.dev` for a deployed Worker.",
    );
  }

  const here = dirname(fileURLToPath(import.meta.url));
  const repoRoot = join(here, "..", "..", "..");
  const outPath = args.outPath ??
    join(repoRoot, "benchmarks", ".tmp", "cloudflare-workers-live.json");

  console.log("=== Live Cloudflare Workers Edge Benchmark ===");
  console.log(`  URL: ${args.url} | Runs/tier: ${args.runs}`);

  const healthRes = await fetch(`${args.url}/health`);
  if (!healthRes.ok) {
    throw new Error(
      `GET ${args.url}/health failed (${healthRes.status}): ${await healthRes
        .text()}`,
    );
  }
  const health = await healthRes.json();
  console.log(`  /health: ${JSON.stringify(health)}`);

  const colos: Record<string, number> = {};
  const tierReports: Record<string, unknown> = {};

  for (const tier of args.tiers) {
    const coldRenderSamples: number[] = [];
    const warmRenderSamples: number[] = [];
    const wallSamples: number[] = [];
    let pdfBytes = 0;

    for (let i = 0; i < args.runs; i++) {
      const t0 = performance.now();
      const res = await fetch(`${args.url}/bench?tier=${tier}`, {
        headers: { "cache-control": "no-cache" },
      });
      const wallMs = round2(performance.now() - t0);
      if (!res.ok) {
        throw new Error(
          `GET /bench?tier=${tier} failed (${res.status}): ${await res.text()}`,
        );
      }
      const data = (await res.json()) as BenchJsonResponse;
      if (!data.ok) {
        throw new Error(
          `GET /bench?tier=${tier} returned error: ${JSON.stringify(data)}`,
        );
      }
      pdfBytes = data.pdfBytes;
      wallSamples.push(wallMs);
      colos[data.colo] = (colos[data.colo] ?? 0) + 1;
      if (data.cold) {
        coldRenderSamples.push(data.renderMs);
      } else {
        warmRenderSamples.push(data.renderMs);
      }
    }

    const warmStats = computeLatencyStats(warmRenderSamples);
    const wallStats = computeLatencyStats(wallSamples);
    tierReports[tier] = {
      pdfBytes,
      coldSamples: coldRenderSamples.length,
      coldRenderMs: computeLatencyStats(coldRenderSamples),
      warmSamples: warmRenderSamples.length,
      warmRenderMs: warmStats,
      endToEndWallMs: wallStats,
    };

    console.log(
      `  [${tier}] cold=${coldRenderSamples.length} | warm render p50=${warmStats.p50Ms} ms p95=${warmStats.p95Ms} ms | e2e p50=${wallStats.p50Ms} ms | pdf=${
        (pdfBytes / 1024).toFixed(1)
      } KB`,
    );
  }

  // Verify POST /render endpoint on the live Worker.
  const renderRes = await fetch(`${args.url}/render`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({
      html: "<h1>Cloudflare Edge Render Smoke Test</h1>",
      options: { format: "A4", printBackground: true },
    }),
  });
  if (!renderRes.ok) {
    throw new Error(
      `POST /render failed (${renderRes.status}): ${await renderRes.text()}`,
    );
  }
  const renderBytes = new Uint8Array(await renderRes.arrayBuffer());
  const header = new TextDecoder().decode(renderBytes.subarray(0, 5));
  if (header !== "%PDF-") {
    throw new Error(`POST /render returned invalid PDF header: ${header}`);
  }

  const report = {
    mode: "cloudflare-live",
    timestamp: new Date().toISOString(),
    url: args.url,
    runsPerTier: args.runs,
    colos,
    renderEndpointSmoke: {
      pdfBytes: renderBytes.byteLength,
      renderMs: round2(Number(renderRes.headers.get("x-render-ms") ?? "0")),
      colo: renderRes.headers.get("x-cf-colo") ?? "unknown",
    },
    tiers: tierReports,
  };

  await Deno.mkdir(dirname(outPath), { recursive: true });
  await Deno.writeTextFile(outPath, `${JSON.stringify(report, null, 2)}\n`);
  console.log(`\nLive Cloudflare Workers edge report written to ${outPath}`);
}

if (import.meta.main) {
  const args = parseCliArgs(Deno.args);
  if (args.local) {
    await runLocalBenchmark(args);
  } else {
    await runLiveEdgeBenchmark(args);
  }
}
