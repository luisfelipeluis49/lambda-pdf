#!/usr/bin/env -S deno run -A
/**
 * End-to-end Cloudflare Workers (`workerd`) verification script.
 *
 * 1. Bundles `workers.ts` with `esbuild` (`platform: "browser"`, ZERO `nodejs_compat`)
 *    and reports its size (Cloudflare allows 64 MiB uncompressed on every plan;
 *    `tools/build_wasm.ts` holds the stricter budget of the engine itself).
 * 2. Boots a real Cloudflare `workerd` isolate via `miniflare` (`compatibilityFlags: []`)
 *    with `_wasm/lambda_pdf_wasm.wasm` loaded as a static `CompiledWasm` module.
 * 3. Verifies Puppeteer drop-in API, `createPDFStream()`, Tiers 1/2/4/6, warm loop
 *    latency, and graceful filesystem error handling.
 */

import { build } from "npm:esbuild@0.25";
import { Miniflare } from "npm:miniflare@3";
import { gzipSync } from "node:zlib";
import { COMPLEXITY_FIXTURES } from "../benchmarks/fixtures/index.ts";

/** Worker size limit on the Free and Paid plans, uncompressed. */
const CF_MAX_BYTES = 64 * 1024 * 1024;

function assert(cond: unknown, msg: string): asserts cond {
  if (!cond) throw new Error(`test_workers failed: ${msg}`);
}

async function main(): Promise<void> {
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
  const totalBytes = workersJsBytes.byteLength + wasmBytes.byteLength;

  console.log("=== Cloudflare Workers Bundle Audit (ZERO nodejs_compat) ===");
  console.log(
    `  Bundled workers.js: ${
      (workersJsBytes.byteLength / 1024).toFixed(1)
    } KB raw | ${(workersJsGz / 1024).toFixed(1)} KB gzip`,
  );
  console.log(
    `  Static .wasm:       ${
      (wasmBytes.byteLength / 1024 / 1024).toFixed(2)
    } MB raw | ${(wasmGz / 1024 / 1024).toFixed(3)} MiB gzip`,
  );
  console.log(
    `  TOTAL WORKER SIZE:  ${
      (totalBytes / 1024 / 1024).toFixed(2)
    } MiB uncompressed (Cloudflare limit: 64 MiB)`,
  );
  assert(
    totalBytes <= CF_MAX_BYTES,
    `Worker of ${
      (totalBytes / 1024 / 1024).toFixed(2)
    } MiB exceeds Cloudflare's 64 MiB limit`,
  );

  const workerScript = `
import wasm from "./lambda_pdf_wasm.wasm";
import puppeteer, { init, pdf, createPDFStream } from "./workers_bundle.mjs";

init(wasm);

export default {
  async fetch(request) {
    const url = new URL(request.url);
    try {
      if (url.pathname === "/hello") {
        const t0 = performance.now();
        const browser = await puppeteer.launch();
        const page = await browser.newPage();
        await page.setContent("<h1>Hello from Cloudflare workerd!</h1><p>Zero Chromium, zero nodejs_compat.</p>");
        const bytes = await page.pdf({ format: "A4", printBackground: true });
        await browser.close();
        return new Response(bytes, {
          headers: {
            "content-type": "application/pdf",
            "x-render-ms": (performance.now() - t0).toFixed(2),
          },
        });
      }
      if (url.pathname === "/stream") {
        const stream = await createPDFStream("<h1>Streaming PDF from workerd</h1>", { format: "Letter" });
        return new Response(stream, { headers: { "content-type": "application/pdf" } });
      }
      if (url.pathname === "/render") {
        const body = await request.json();
        const t0 = performance.now();
        const bytes = await pdf(body.html, body.options);
        return new Response(bytes, {
          headers: {
            "content-type": "application/pdf",
            "x-render-ms": (performance.now() - t0).toFixed(2),
          },
        });
      }
      if (url.pathname === "/fs-error") {
        await pdf("<p>hi</p>", { path: "/tmp/should-fail.pdf" });
        return new Response("unexpected ok", { status: 500 });
      }
      return new Response("not found", { status: 404 });
    } catch (err) {
      return new Response(String(err?.message ?? err), { status: 500 });
    }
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
    console.log(
      "\n=== Running Live Requests Inside Real Cloudflare workerd ===",
    );

    const rHello = await mf.dispatchFetch("http://worker.local/hello");
    const helloBytes = new Uint8Array(await rHello.arrayBuffer());
    assert(rHello.status === 200, `/hello status ${rHello.status}`);
    assert(
      new TextDecoder().decode(helloBytes.subarray(0, 5)) === "%PDF-",
      "/hello output is not a PDF",
    );
    console.log(
      `  /hello (cold): status=200, ms=${
        rHello.headers.get("x-render-ms")
      }, bytes=${helloBytes.byteLength}`,
    );

    const rStream = await mf.dispatchFetch("http://worker.local/stream");
    const streamBytes = new Uint8Array(await rStream.arrayBuffer());
    assert(rStream.status === 200, `/stream status ${rStream.status}`);
    assert(
      new TextDecoder().decode(streamBytes.subarray(0, 5)) === "%PDF-",
      "/stream output is not a PDF",
    );
    console.log(`  /stream:       status=200, bytes=${streamBytes.byteLength}`);

    for (const idx of [0, 1, 3, 5]) {
      const fx = COMPLEXITY_FIXTURES[idx];
      const res = await mf.dispatchFetch("http://worker.local/render", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ html: fx.html, options: fx.pdfOptions }),
      });
      const bytes = new Uint8Array(await res.arrayBuffer());
      assert(res.status === 200, `${fx.id} status ${res.status}`);
      assert(
        new TextDecoder().decode(bytes.subarray(0, 5)) === "%PDF-",
        `${fx.id} output is not a PDF`,
      );
      console.log(
        `  /${fx.id.padEnd(23)}: status=200, ms=${
          res.headers.get("x-render-ms")
        }, kb=${(bytes.byteLength / 1024).toFixed(1)}`,
      );
    }

    const t2 = COMPLEXITY_FIXTURES[1];
    const warmTimes: number[] = [];
    for (let i = 0; i < 10; i++) {
      const res = await mf.dispatchFetch("http://worker.local/render", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ html: t2.html, options: t2.pdfOptions }),
      });
      assert(res.status === 200, `warm iter ${i} failed`);
      await res.arrayBuffer();
      warmTimes.push(Number(res.headers.get("x-render-ms")));
    }
    warmTimes.sort((a, b) => a - b);
    console.log(
      `  10x warm Tier 2 in workerd: p50=${warmTimes[4]} ms, min=${
        warmTimes[0]
      } ms, max=${warmTimes[9]} ms`,
    );

    const rFs = await mf.dispatchFetch("http://worker.local/fs-error");
    const fsMsg = await rFs.text();
    assert(
      rFs.status === 500 &&
        fsMsg.includes("Filesystem access is not available"),
      `Unexpected /fs-error: ${fsMsg}`,
    );
    console.log(`  /fs-error:     status=500 (expected graceful error)`);
    console.log("\nCloudflare Workers workerd integration suite PASSED.");
  } finally {
    await mf.dispose();
  }
}

await main();
