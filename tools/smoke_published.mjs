#!/usr/bin/env node
/**
 * Post-publish smoke test: renders one page with Node.js and one inside
 * Cloudflare `workerd`, using an installed copy of `@pdfs/lambda-pdf`.
 *
 * The registry can alter files between the local build and the download (JSR
 * renames the import modules inside `.wasm` files, issue #15), so this must run
 * against a real install, never against this repository's own build output.
 *
 * Usage: node tools/smoke_published.mjs <install-dir>
 *
 * `<install-dir>` needs `@pdfs/lambda-pdf`, `esbuild`, and `miniflare` in its
 * `node_modules`, and `"type": "module"` in its `package.json`.
 */

import assert from "node:assert/strict";
import { Buffer } from "node:buffer";
import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { join, resolve } from "node:path";
import process from "node:process";

const WASM_PATH = "node_modules/@pdfs/lambda-pdf/_wasm/lambda_pdf_wasm.wasm";

if (!process.argv[2]) {
  console.error("Usage: node tools/smoke_published.mjs <install-dir>");
  process.exit(2);
}
const installDir = resolve(process.argv[2]);
const requireFromInstall = createRequire(join(installDir, "package.json"));

function assertPdf(bytes) {
  const text = Buffer.from(bytes).toString("latin1");
  assert.ok(
    text.startsWith("%PDF-") && text.trimEnd().endsWith("%%EOF"),
    `Output is not a PDF: ${text.slice(0, 200)}`,
  );
  return `${bytes.length} byte PDF`;
}

function renderInNode() {
  writeFileSync(
    join(installDir, "render.mjs"),
    `import { writeFileSync } from "node:fs";
import { pdf } from "@pdfs/lambda-pdf";
writeFileSync("node.pdf", await pdf("<h1>Hello from Node.js</h1>"));
`,
  );
  execFileSync(process.execPath, ["render.mjs"], {
    cwd: installDir,
    stdio: "inherit",
  });
  return assertPdf(readFileSync(join(installDir, "node.pdf")));
}

async function renderInWorkerd() {
  // Same imports as the Cloudflare Workers example in README.md.
  mkdirSync(join(installDir, "src"), { recursive: true });
  writeFileSync(
    join(installDir, "src/index.js"),
    `import wasm from "../${WASM_PATH}";
import { init, pdf } from "@pdfs/lambda-pdf/workers";
init(wasm);
export default {
  async fetch() {
    try {
      return new Response(await pdf("<h1>Hello from workerd</h1>"));
    } catch (err) {
      return new Response(String(err), { status: 500 });
    }
  },
};
`,
  );
  const bundle = await requireFromInstall("esbuild").build({
    absWorkingDir: installDir,
    entryPoints: ["src/index.js"],
    bundle: true,
    format: "esm",
    platform: "browser",
    target: "es2022",
    external: ["*.wasm"],
    write: false,
  });
  const { Miniflare } = requireFromInstall("miniflare");
  const mf = new Miniflare({
    compatibilityDate: "2025-07-01",
    compatibilityFlags: [],
    modules: [
      {
        type: "ESModule",
        path: "src/index.js",
        contents: bundle.outputFiles[0].text,
      },
      {
        type: "CompiledWasm",
        path: WASM_PATH,
        contents: readFileSync(join(installDir, WASM_PATH)),
      },
    ],
  });
  try {
    const res = await mf.dispatchFetch("http://worker.local/");
    const bytes = new Uint8Array(await res.arrayBuffer());
    assert.equal(res.status, 200, Buffer.from(bytes).toString("utf8"));
    return assertPdf(bytes);
  } finally {
    await mf.dispose();
  }
}

const { version } = JSON.parse(
  readFileSync(
    join(installDir, "node_modules/@pdfs/lambda-pdf/package.json"),
    "utf8",
  ),
);
console.log(`Installed @pdfs/lambda-pdf@${version}`);

// Run both so that one failure does not hide the state of the other runtime.
for (
  const [runtime, render] of [
    [`Node.js ${process.version}`, renderInNode],
    ["Cloudflare workerd", renderInWorkerd],
  ]
) {
  try {
    console.log(`PASS ${runtime}: ${await render()}`);
  } catch (err) {
    console.error(`FAIL ${runtime}: ${err.message}`);
    process.exitCode = 1;
  }
}
