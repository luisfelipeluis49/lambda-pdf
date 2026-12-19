/**
 * Disk footprint audit comparing `@pdfs/lambda-pdf` artifacts against local
 * headless Chromium and published `@sparticuz/chromium` / AWS Lambda limits.
 */

import { join } from "node:path";
import type { PackageSizeAudit } from "./schema.ts";
import { round2 } from "./lib/stats.ts";

const BYTES_PER_MB = 1024 * 1024;
const JSR_PUBLISH_FILES = [
  "mod.ts",
  "_wasm/lambda_pdf_wasm.mjs",
  "_wasm/lambda_pdf_wasm.d.ts",
  "README.md",
  "LICENSE",
];

// Published reference footprint for `@sparticuz/chromium` Lambda layer (v131+).
const SPARTICUZ_ZIP_REFERENCE_MB = 62.5;
const SPARTICUZ_UNPACKED_REFERENCE_MB = 286.0;
const AWS_LAMBDA_ZIP_LIMIT_MB = 50;
const AWS_LAMBDA_UNZIPPED_LIMIT_MB = 250;

async function statSizeBytes(path: string): Promise<number> {
  try {
    const info = await Deno.stat(path);
    return info.isFile ? info.size : 0;
  } catch {
    return 0;
  }
}

async function gzipSizeBytes(data: Uint8Array): Promise<number> {
  const cs = new CompressionStream("gzip");
  const writer = cs.writable.getWriter();
  const writePromise = writer.write(data.slice()).then(() => writer.close());
  const reader = cs.readable.getReader();
  let total = 0;
  while (true) {
    const { value, done } = await reader.read();
    if (done) {
      break;
    }
    total += value.byteLength;
  }
  await writePromise;
  return total;
}

async function measureSrcDirectoryBytes(repoRoot: string): Promise<number> {
  const srcDir = join(repoRoot, "src");
  let total = 0;
  try {
    for await (const entry of Deno.readDir(srcDir)) {
      if (entry.isFile && entry.name.endsWith(".ts")) {
        total += await statSizeBytes(join(srcDir, entry.name));
      }
    }
  } catch {
    // Ignore missing src directory.
  }
  return total;
}

/**
 * Measures exact on-disk sizes of the Wasm binary, gzipped Wasm, inline ESM
 * bundle, JSR publish manifest total, and local Chromium binary directory.
 */
export async function auditPackageSizes(
  repoRoot: string,
  chromiumBinaryDirMb: number,
): Promise<PackageSizeAudit> {
  const rawWasmPath = join(
    repoRoot,
    "target",
    "wasm32-unknown-emscripten",
    "release",
    "lambda_pdf_wasm.wasm",
  );
  const inlineEsmPath = join(repoRoot, "_wasm", "lambda_pdf_wasm.mjs");

  const [rawWasmBytes, inlineEsmBytes, srcBytes, ...manifestSizes] =
    await Promise.all([
      statSizeBytes(rawWasmPath),
      statSizeBytes(inlineEsmPath),
      measureSrcDirectoryBytes(repoRoot),
      ...JSR_PUBLISH_FILES.map((rel) => statSizeBytes(join(repoRoot, rel))),
    ]);

  let gzipWasmBytes = 0;
  if (rawWasmBytes > 0) {
    const rawData = await Deno.readFile(rawWasmPath);
    gzipWasmBytes = await gzipSizeBytes(rawData);
  }

  const jsrTotalBytes = srcBytes +
    manifestSizes.reduce((acc, s) => acc + s, 0);

  return {
    lambdaPdfRawWasmMb: round2(rawWasmBytes / BYTES_PER_MB),
    lambdaPdfGzipWasmMb: round2(gzipWasmBytes / BYTES_PER_MB),
    lambdaPdfInlineEsmMb: round2(inlineEsmBytes / BYTES_PER_MB),
    lambdaPdfJsrTotalMb: round2(jsrTotalBytes / BYTES_PER_MB),
    chromiumBinaryDirMb: round2(chromiumBinaryDirMb),
    sparticuzZipReferenceMb: SPARTICUZ_ZIP_REFERENCE_MB,
    sparticuzUnpackedReferenceMb: SPARTICUZ_UNPACKED_REFERENCE_MB,
    awsLambdaZipLimitMb: AWS_LAMBDA_ZIP_LIMIT_MB,
    awsLambdaUnzippedLimitMb: AWS_LAMBDA_UNZIPPED_LIMIT_MB,
  };
}
