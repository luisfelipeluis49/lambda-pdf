# Cloudflare Workers Edge Benchmark Harness (`@pdfs/lambda-pdf/workers`)

Deployable Cloudflare Workers harness measuring real edge isolate cold starts,
warm steady-state PDF rendering latency, and PoP (`request.cf.colo`) telemetry
with **zero `nodejs_compat`** and **zero Chromium**.

Cloudflare allows 64 MiB per Worker, uncompressed, on the Free and Paid plans.
There is no limit on the compressed size. The limits that matter for PDFs are
CPU time (10 ms per request on Free, 30 s by default on Paid) and 128 MB of
memory, so deploy on the Paid plan to benchmark anything larger than a label.

| Bundle                         | Import specifier                  | `.wasm`   |
| ------------------------------ | --------------------------------- | --------- |
| **Full** (Sans + Serif + Mono) | `@pdfs/lambda-pdf/wasm.wasm`      | ~7.36 MiB |
| **Lite** (Sans Regular + Bold) | `@pdfs/lambda-pdf/wasm-lite.wasm` | ~6.51 MiB |

## Endpoints

- `GET /health` — isolate liveness & `colo` check (does not warm the renderer)
- `GET /bench?tier=tier1|tier2|tier4|tier6` — renders a built-in complexity
  fixture and returns JSON `{ cold, tier, renderMs, pdfBytes, colo }`
- `POST /render` — accepts `{ html, options }` and returns `application/pdf`
  with `x-render-ms` and `x-cf-colo` headers

## 1. Local `workerd` Benchmark (No Cloudflare Account Required)

Bundle the exact `src/index.ts` Worker with `esbuild` (`platform: "browser"`,
zero `nodejs_compat`) and execute inside real Cloudflare `workerd` (via
`miniflare@3`) for both full and `wasm-lite` binaries:

```sh
deno run -A benchmarks/cloud/cloudflare-workers/run_cf_bench.ts --local
```

This writes a structured JSON report to
`benchmarks/.tmp/cloudflare-workers-local.json` (override with `--out <path>`).

## 2. Deploy to Cloudflare Workers

The Worker uses the smaller `wasm-lite` engine. To deploy the full one, change
the `.wasm` import in `src/index.ts` to `@pdfs/lambda-pdf/wasm.wasm`.

```sh
cd benchmarks/cloud/cloudflare-workers
npm init -y && npm pkg set type=module
npm install @pdfs/lambda-pdf
npm install -D wrangler
npx wrangler deploy
```

## 3. Run Live Edge Benchmarks

From the repository root, invoke the deployed Worker across Tiers 1, 2, 4, and
6:

```sh
deno run -A benchmarks/cloud/cloudflare-workers/run_cf_bench.ts \
  --url https://your-worker.workers.dev \
  --runs 20 \
  --out benchmarks/.tmp/cloudflare-workers-live.json
```

## 4. Clean Up Deployed Worker

Remove the Worker after collecting edge benchmarks:

```sh
cd benchmarks/cloud/cloudflare-workers
npx wrangler delete
```
