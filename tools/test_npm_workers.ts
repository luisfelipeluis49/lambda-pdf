#!/usr/bin/env -S deno run -A
/**
 * End-to-end verification of the companion npm package (`dist/npm/`):
 *
 * 1. Builds `dist/npm/` via `deno task build:npm` if missing (or reads `dist/npm/`).
 * 2. Validates `package.json` exports & TypeScript `.d.ts` declarations (`deno check`).
 * 3. Verifies Node.js ESM consumption: `import { pdf } from "./dist/npm/mod.mjs"`.
 * 4. Verifies Cloudflare Workers `workerd` consumption (ZERO `nodejs_compat`) using
 *    `dist/npm/workers.mjs` + `dist/npm/_wasm/lambda_pdf_wasm_lite.wasm`:
 *    - Enforces total gzipped Worker upload < 2.60 MiB (> 400 KB headroom under CF 3.000 MiB Free cap).
 *    - Renders `/hello` (including bold/italic/serif/monospace fallback) and Tier 2 invoice.
 *    - Measures 10x warm Tier 2 p50 latency inside real `workerd`.
 */

// deno-lint-ignore no-import-prefix
import { build, stop } from "npm:esbuild@0.25";
// deno-lint-ignore no-import-prefix
import { Miniflare } from "npm:miniflare@3";
import { gzipSync } from "node:zlib";
import { COMPLEXITY_FIXTURES } from "../benchmarks/fixtures/index.ts";

const DIST_DIR = "dist/npm";
const CF_FREE_CAP_BYTES = 3 * 1024 * 1024;
const LITE_UPLOAD_MAX_BYTES = Math.floor(2.6 * 1024 * 1024);

function assert(cond: unknown, msg: string): asserts cond {
  if (!cond) throw new Error(`test_npm_workers failed: ${msg}`);
}

async function fileExists(path: string): Promise<boolean> {
  try {
    const stat = await Deno.stat(path);
    return stat.isFile;
  } catch {
    return false;
  }
}

async function runCmdCapture(
  cmd: string[],
): Promise<{ stdout: string; stderr: string }> {
  const proc = new Deno.Command(cmd[0], {
    args: cmd.slice(1),
    stdout: "piped",
    stderr: "piped",
  });
  const out = await proc.output();
  const stdout = new TextDecoder().decode(out.stdout);
  const stderr = new TextDecoder().decode(out.stderr);
  if (!out.success) {
    throw new Error(
      `Command failed (${out.code}): ${cmd.join(" ")}\n${stdout}\n${stderr}`,
    );
  }
  return { stdout, stderr };
}

async function verifyTypeDeclarations(): Promise<void> {
  const tmpFile = await Deno.makeTempFile({
    dir: Deno.cwd(),
    prefix: ".tmp_npm_types_check_",
    suffix: ".ts",
  });
  try {
    const typeCheckSource = `
import puppeteerDefault, {
  type AssetSecurityOptions,
  Browser,
  type CookieParam,
  createPDFStream,
  launch,
  type NetworkPolicy,
  Page,
  PAPER_FORMATS_INCHES,
  PAPER_FORMATS_PT,
  PAPER_FORMATS_PX,
  pdf,
  type PDFAttachment,
  type PDFEncryptionOptions,
  type PDFMetadata,
  type PDFOptions,
  type PDFSignCallback,
  type RenderWarning,
} from "./${DIST_DIR}/mod.mjs";
import workersDefault, {
  type AssetSecurityOptions as WorkersAssetSecurityOptions,
  type CookieParam as WorkersCookieParam,
  init,
  pdf as workersPdf,
  type PaperFormat,
  type RenderWarning as WorkersRenderWarning,
} from "./${DIST_DIR}/workers.mjs";
import wasmModule from "./${DIST_DIR}/wasm.d.ts";

const sec: AssetSecurityOptions = { blockPrivateIPs: true, maxRedirects: 3 };
const netPolicy: NetworkPolicy = sec;
const workersSec: WorkersAssetSecurityOptions = netPolicy;
const att: PDFAttachment = { name: "factur-x.xml", data: "<xml/>", mimeType: "text/xml", relationship: "Alternative" };
const enc: PDFEncryptionOptions = { userPassword: "u", ownerPassword: "o", permissions: { printing: "highResolution", copying: true } };
const meta: PDFMetadata = { title: "Doc", pdfa: "3b", pdfua: true };
const signer: PDFSignCallback = (digest: Uint8Array) => digest;
const cookie: CookieParam = { name: "sid", value: "abc", domain: "example.com", path: "/" };
const _wCookie: WorkersCookieParam = cookie;
const onWarning = (w: RenderWarning): void => { const _ww: WorkersRenderWarning = w; void _ww; };
const opts: PDFOptions = {
  format: "A4" satisfies PaperFormat,
  printBackground: true,
  imageQuality: 85,
  maxImageDpi: 150,
  metadata: meta,
  attachments: [att],
  encryption: enc,
  sign: signer,
  security: workersSec,
  onWarning,
};
const _checkMod: () => Promise<Uint8Array> = () => pdf("<h1>hi</h1>", opts);
const _checkStream: () => Promise<ReadableStream<Uint8Array>> = () =>
  createPDFStream("<h1>hi</h1>", opts);
const _checkLaunch: () => Promise<Browser> = () => launch({ onWarning });
const _checkPage: Page = new Page({ onWarning });
const _checkPageMethods = async (b: Browser, p: Page): Promise<boolean> => {
  p.setDefaultNavigationTimeout(10_000);
  await p.setExtraHTTPHeaders({ Authorization: "Bearer tok" });
  await p.setUserAgent("CustomUA/1.0");
  await p.setCookie(cookie);
  await p.setJavaScriptEnabled(false);
  return b.isConnected();
};
const _checkDefault: typeof puppeteerDefault.pdf = pdf;
const _checkWorkersInit: (m: WebAssembly.Module) => void = init;
const _checkWasm: WebAssembly.Module = wasmModule;
const _checkWorkers: () => Promise<Uint8Array> = () => {
  workersDefault.init(_checkWasm);
  return workersPdf("<h1>edge</h1>", opts);
};
void [
  PAPER_FORMATS_INCHES,
  PAPER_FORMATS_PT,
  PAPER_FORMATS_PX,
  _wCookie,
  _checkMod,
  _checkStream,
  _checkLaunch,
  _checkPage,
  _checkPageMethods,
  _checkDefault,
  _checkWorkersInit,
  _checkWorkers,
];
`;
    await Deno.writeTextFile(tmpFile, typeCheckSource);
    await runCmdCapture([Deno.execPath(), "check", tmpFile]);
    console.log(
      "  TypeScript declarations: PASS (mod.d.ts, workers.d.ts, wasm.d.ts)",
    );
  } finally {
    await Deno.remove(tmpFile).catch(() => {});
  }
}

async function verifyNodeEsm(): Promise<void> {
  const script = `
import { pdf } from "./${DIST_DIR}/mod.mjs";
const bytes = await pdf("<h1>Hello from npm package in Node.js!</h1><p>Zero Chromium.</p>", {
  format: "A4",
  printBackground: true,
});
if (!(bytes instanceof Uint8Array)) throw new Error("Expected Uint8Array");
if (bytes.byteLength < 500) throw new Error("PDF too small: " + bytes.byteLength);
const header = new TextDecoder().decode(bytes.subarray(0, 5));
if (header !== "%PDF-") throw new Error("Invalid PDF header: " + header);
console.log(JSON.stringify({ bytes: bytes.byteLength, header }));
`;
  const { stdout } = await runCmdCapture([
    "node",
    "--input-type=module",
    "-e",
    script,
  ]);
  const parsed = JSON.parse(stdout.trim()) as { bytes: number; header: string };
  assert(parsed.header === "%PDF-", `Node.js output header: ${parsed.header}`);
  console.log(
    `  Node.js ESM import:      PASS (mod.mjs -> ${parsed.bytes} bytes, ${parsed.header})`,
  );
}

async function verifyEsbuildTreeShakingLaunch(): Promise<void> {
  const entrySource = `
import { launch } from "./${DIST_DIR}/mod.mjs";

const browser = await launch({ security: { blockPrivateIPs: true } });
try {
  const page = await browser.newPage();
  await page.setContent("<h1>Tree-Shaken Launch Test</h1><p>esbuild bundle</p>");
  const bytes = await page.pdf({ format: "A4", printBackground: true });
  if (!(bytes instanceof Uint8Array)) throw new Error("Expected Uint8Array");
  if (bytes.byteLength < 500) throw new Error("PDF too small: " + bytes.byteLength);
  const header = new TextDecoder().decode(bytes.subarray(0, 5));
  if (header !== "%PDF-") throw new Error("Invalid PDF header: " + header);
  console.log(JSON.stringify({ bytes: bytes.byteLength, header }));
} finally {
  await browser.close();
}
`;

  const bundled = await build({
    stdin: {
      contents: entrySource,
      resolveDir: Deno.cwd(),
      loader: "js",
    },
    bundle: true,
    treeShaking: true,
    minify: true,
    format: "esm",
    platform: "node",
    target: "es2022",
    write: false,
  });

  const tmpBundle = await Deno.makeTempFile({
    dir: Deno.cwd(),
    prefix: ".tmp_esbuild_treeshake_launch_",
    suffix: ".mjs",
  });
  try {
    await Deno.writeTextFile(tmpBundle, bundled.outputFiles[0].text);
    const { stdout } = await runCmdCapture(["node", tmpBundle]);
    const parsed = JSON.parse(stdout.trim()) as {
      bytes: number;
      header: string;
    };
    assert(
      parsed.header === "%PDF-",
      `Tree-shaken { launch } output header: ${parsed.header}`,
    );
    console.log(
      `  esbuild tree-shake test: PASS ({ launch } -> ${parsed.bytes} bytes, ${parsed.header})`,
    );
  } finally {
    await Deno.remove(tmpBundle).catch(() => {});
  }
}

async function main(): Promise<void> {
  try {
    if (
      !(await fileExists(`${DIST_DIR}/package.json`)) ||
      !(await fileExists(`${DIST_DIR}/_wasm/lambda_pdf_wasm_lite.wasm`))
    ) {
      console.log("dist/npm/ not found; running `deno task build:npm`...");
      const proc = new Deno.Command(Deno.execPath(), {
        args: ["task", "build:npm"],
        stdout: "inherit",
        stderr: "inherit",
      });
      const status = await proc.output();
      if (!status.success) {
        throw new Error(`deno task build:npm failed (${status.code})`);
      }
    }

    console.log("=== Companion npm Package Verification (dist/npm/) ===");
    const pkg = JSON.parse(
      await Deno.readTextFile(`${DIST_DIR}/package.json`),
    ) as {
      name: string;
      version: string;
      type: string;
      sideEffects?: unknown;
      exports: Record<string, unknown>;
    };
    assert(pkg.name === "@pdfs/lambda-pdf", `Unexpected pkg.name: ${pkg.name}`);
    assert(pkg.type === "module", `Unexpected pkg.type: ${pkg.type}`);
    assert(
      Array.isArray(pkg.sideEffects) &&
        pkg.sideEffects.includes("./mod.mjs") &&
        pkg.sideEffects.includes("./src/wasm.mjs"),
      `Unexpected pkg.sideEffects: ${JSON.stringify(pkg.sideEffects)}`,
    );
    assert(Boolean(pkg.exports["."]), "Missing '.' export");
    assert(Boolean(pkg.exports["./workers"]), "Missing './workers' export");
    assert(Boolean(pkg.exports["./wasm"]), "Missing './wasm' export");
    assert(Boolean(pkg.exports["./wasm-lite"]), "Missing './wasm-lite' export");
    console.log(
      `  package.json manifest:   PASS (${pkg.name}@${pkg.version}, exports: ${
        Object.keys(pkg.exports).join(", ")
      })`,
    );

    await verifyTypeDeclarations();
    await verifyNodeEsm();
    await verifyEsbuildTreeShakingLaunch();

    // Bundle dist/npm/workers.mjs with esbuild (browser platform, zero nodejs_compat).
    const bundled = await build({
      entryPoints: [`${DIST_DIR}/workers.mjs`],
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

    const fullWasmBytes = await Deno.readFile(
      `${DIST_DIR}/_wasm/lambda_pdf_wasm.wasm`,
    );
    const fullWasmGz = gzipSync(fullWasmBytes, { level: 9 }).byteLength;

    const liteWasmBytes = await Deno.readFile(
      `${DIST_DIR}/_wasm/lambda_pdf_wasm_lite.wasm`,
    );
    const liteWasmGz = gzipSync(liteWasmBytes, { level: 9 }).byteLength;

    const totalLiteGz = workersJsGz + liteWasmGz;
    const headroomKb = (CF_FREE_CAP_BYTES - totalLiteGz) / 1024;

    console.log(
      "\n=== Cloudflare Workers Lite Upload Audit (ZERO nodejs_compat) ===",
    );
    console.log(
      `  Bundled workers.mjs: ${
        (workersJsBytes.byteLength / 1024).toFixed(1)
      } KB raw | ${(workersJsGz / 1024).toFixed(1)} KB gzip`,
    );
    console.log(
      `  Full .wasm:          ${
        (fullWasmBytes.byteLength / 1024 / 1024).toFixed(2)
      } MB raw | ${(fullWasmGz / 1024 / 1024).toFixed(3)} MiB gzip`,
    );
    console.log(
      `  Lite .wasm:          ${
        (liteWasmBytes.byteLength / 1024 / 1024).toFixed(2)
      } MB raw | ${(liteWasmGz / 1024 / 1024).toFixed(3)} MiB gzip (-${
        ((fullWasmGz - liteWasmGz) / 1024).toFixed(1)
      } KB gzip)`,
    );
    console.log(
      `  TOTAL LITE UPLOAD:   ${
        (totalLiteGz / 1024 / 1024).toFixed(3)
      } MiB gzip (CF Free 3.000 MiB headroom: ${headroomKb.toFixed(1)} KB)`,
    );
    assert(
      totalLiteGz < LITE_UPLOAD_MAX_BYTES,
      `Lite Worker upload ${
        (totalLiteGz / 1024 / 1024).toFixed(3)
      } MiB exceeds strict 2.600 MiB ceiling`,
    );

    const workerScript = `
import wasmLite from "./lambda_pdf_wasm_lite.wasm";
import { init, pdf } from "./workers_bundle.mjs";

init(wasmLite);

export default {
  async fetch(request) {
    const url = new URL(request.url);
    try {
      if (url.pathname === "/hello") {
        const t0 = performance.now();
        const html = \`<!doctype html>
<html>
<body style="font-family: sans-serif; padding: 24px;">
  <h1>Hello from @pdfs/lambda-pdf/wasm-lite!</h1>
  <p>Regular, <strong>bold</strong>, <em>italic</em>, and <strong><em>bold italic</em></strong>.</p>
  <p style="font-family: Georgia, serif;">Serif fallback paragraph.</p>
  <pre style="font-family: ui-monospace, monospace;">const mode = "workers-lite";</pre>
</body>
</html>\`;
        const bytes = await pdf(html, { format: "A4", printBackground: true });
        return new Response(bytes, {
          headers: {
            "content-type": "application/pdf",
            "x-render-ms": (performance.now() - t0).toFixed(2),
          },
        });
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
          path: "lambda_pdf_wasm_lite.wasm",
          contents: liteWasmBytes,
        },
      ],
    });

    try {
      console.log(
        "\n=== Running Live Requests in Real Cloudflare workerd (wasm-lite) ===",
      );

      const rHello = await mf.dispatchFetch("http://worker.local/hello");
      const helloBytes = new Uint8Array(await rHello.arrayBuffer());
      assert(rHello.status === 200, `/hello status ${rHello.status}`);
      assert(
        new TextDecoder().decode(helloBytes.subarray(0, 5)) === "%PDF-",
        "/hello output is not a PDF",
      );
      console.log(
        `  /hello (cold):       status=200, ms=${
          rHello.headers.get("x-render-ms")
        }, bytes=${helloBytes.byteLength}`,
      );

      const t2 = COMPLEXITY_FIXTURES[1];
      const rT2 = await mf.dispatchFetch("http://worker.local/render", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ html: t2.html, options: t2.pdfOptions }),
      });
      const t2Bytes = new Uint8Array(await rT2.arrayBuffer());
      assert(rT2.status === 200, `Tier 2 status ${rT2.status}`);
      assert(
        new TextDecoder().decode(t2Bytes.subarray(0, 5)) === "%PDF-",
        "Tier 2 output is not a PDF",
      );
      console.log(
        `  /${t2.id.padEnd(19)}: status=200, ms=${
          rT2.headers.get("x-render-ms")
        }, kb=${(t2Bytes.byteLength / 1024).toFixed(1)}`,
      );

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
        `  10x warm Tier 2 (wasm-lite): p50=${warmTimes[4]} ms, min=${
          warmTimes[0]
        } ms, max=${warmTimes[9]} ms`,
      );
      console.log(
        "\nCompanion npm package + wasm-lite workerd verification PASSED.",
      );
    } finally {
      await mf.dispose();
    }
  } finally {
    await stop();
  }
}

await main();
