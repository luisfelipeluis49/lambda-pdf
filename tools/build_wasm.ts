#!/usr/bin/env -S deno run -A
/**
 * Build pipeline for `@pdfs/lambda-pdf`.
 *
 * Compiles `rs_lib` (`lambda_pdf_wasm` bin) to `wasm32-unknown-emscripten` using
 * `tools/emcc-linker.sh`, gzip-compresses the `.wasm` binary, and emits a single
 * self-contained ESM bundle `_wasm/lambda_pdf_wasm.js` (+ `.d.ts`) that runs
 * identically in Deno, Node.js 18+, AWS Lambda, Bun, and Web Workers.
 */

const MAX_PACKAGE_BYTES = 18 * 1024 * 1024; // 18 MB safety ceiling under JSR's 20 MB cap
const CHUNK_SIZE = 65_536;

function parseArgs(args: string[]): { debug: boolean; out: string } {
  let debug = false;
  let out = "_wasm";
  for (let i = 0; i < args.length; i++) {
    if (args[i] === "--debug") debug = true;
    else if (args[i] === "--out" && args[i + 1]) out = args[++i];
  }
  return { debug, out };
}

function bytesToBase64(bytes: Uint8Array): string {
  // Chunk by a multiple of 3 (24,576 bytes) so intermediate btoa() calls never emit `=` padding.
  const parts: string[] = [];
  const step = 24_576;
  for (let offset = 0; offset < bytes.length; offset += step) {
    const slice = bytes.subarray(offset, Math.min(offset + step, bytes.length));
    let binary = "";
    for (let i = 0; i < slice.length; i++) {
      binary += String.fromCharCode(slice[i]);
    }
    parts.push(btoa(binary));
  }
  return parts.join("");
}

async function gzipBytes(bytes: Uint8Array): Promise<Uint8Array> {
  const stream = new Blob([bytes]).stream().pipeThrough(
    new CompressionStream("gzip"),
  );
  const buf = await new Response(stream).arrayBuffer();
  return new Uint8Array(buf);
}

async function resolveEmccEnv(): Promise<Record<string, string>> {
  const env: Record<string, string> = { ...Deno.env.toObject() };
  // Auto-discover ~/.cache/emsdk or $EMSDK if emcc is not already 4.x in PATH.
  const home = env.HOME ?? "";
  const candidates = [
    env.EMSDK,
    home ? `${home}/.cache/emsdk` : "",
    home ? `${home}/emsdk` : "",
  ].filter(Boolean) as string[];

  for (const root of candidates) {
    const emscriptenDir = `${root}/upstream/emscripten`;
    try {
      const stat = await Deno.stat(`${emscriptenDir}/emcc`);
      if (stat.isFile) {
        env.EMSDK = root;
        env.PATH = `${root}:${emscriptenDir}:${env.PATH ?? ""}`;
        break;
      }
    } catch {
      // ignore missing candidate
    }
  }
  return env;
}

async function runCmd(
  cmd: string[],
  env: Record<string, string>,
): Promise<void> {
  console.log(`$ ${cmd.join(" ")}`);
  const proc = new Deno.Command(cmd[0], {
    args: cmd.slice(1),
    env,
    stdout: "inherit",
    stderr: "inherit",
  });
  const status = await proc.output();
  if (!status.success) {
    throw new Error(`Command failed (${status.code}): ${cmd.join(" ")}`);
  }
}

async function main(): Promise<void> {
  const { debug, out } = parseArgs(Deno.args);
  const profile = debug ? "debug" : "release";
  const env = await resolveEmccEnv();
  const cwd = Deno.cwd();
  const linkerPath = `${cwd}/tools/emcc-linker.sh`;
  await Deno.chmod(linkerPath, 0o755);

  const exportedFunctions = [
    "_lambda_pdf_alloc",
    "_lambda_pdf_dealloc",
    "_lambda_pdf_render",
    "_lambda_pdf_result_ptr",
    "_lambda_pdf_result_len",
    "_lambda_pdf_error_ptr",
    "_lambda_pdf_error_len",
    "_lambda_pdf_clear",
    "_malloc",
    "_free",
  ].join(",");

  const rustflags = [
    "-C",
    "panic=abort",
    "-C",
    `linker=${linkerPath}`,
    "-C",
    debug ? "link-arg=-O1" : "link-arg=-Oz",
    "-C",
    "link-arg=-sMODULARIZE=1",
    "-C",
    "link-arg=-sEXPORT_ES6=1",
    "-C",
    "link-arg=-sALLOW_MEMORY_GROWTH=1",
    "-C",
    "link-arg=-sSTACK_SIZE=4194304",
    "-C",
    "link-arg=-sENVIRONMENT=web",
    "-C",
    "link-arg=-sNO_FILESYSTEM=1",
    "-C",
    `link-arg=-sEXPORTED_FUNCTIONS=${exportedFunctions}`,
    "-C",
    "link-arg=-sEXPORTED_RUNTIME_METHODS=HEAPU8",
  ].join(" ");

  env.RUSTFLAGS = rustflags;
  env.TZ = "UTC";
  env.LC_ALL = "C";

  const cargoArgs = [
    "cargo",
    "build",
    "--bin",
    "lambda_pdf_wasm",
    "-p",
    "lambda_pdf_rs",
    "--target",
    "wasm32-unknown-emscripten",
  ];
  if (!debug) cargoArgs.push("--release");

  await runCmd(cargoArgs, env);

  const targetDir = `target/wasm32-unknown-emscripten/${profile}`;
  const emJsPath = `${targetDir}/lambda_pdf_wasm.js`;
  const emWasmPath = `${targetDir}/lambda_pdf_wasm.wasm`;

  const emJsRaw = await Deno.readTextFile(emJsPath);
  const wasmBytes = await Deno.readFile(emWasmPath);
  const wasmGz = await gzipBytes(wasmBytes);
  const wasmB64 = bytesToBase64(wasmGz);

  // Rewrite Emscripten's `export default Module;` into a local const so we can
  // wrap it cleanly inside our single-file ESM module with zero external files.
  const rewrittenEmJs = emJsRaw.replace(
    /export\s+default\s+Module\s*;?/,
    "const __createEmscriptenModule = Module;",
  );
  if (rewrittenEmJs === emJsRaw) {
    throw new Error(
      "Could not locate `export default Module;` in Emscripten JS output.",
    );
  }

  // Split base64 into 64 KB chunks for fast JS parsing across runtimes.
  const chunks: string[] = [];
  for (let i = 0; i < wasmB64.length; i += CHUNK_SIZE) {
    chunks.push(JSON.stringify(wasmB64.slice(i, i + CHUNK_SIZE)));
  }

  const bundleJs = `/* @ts-self-types="./lambda_pdf_wasm.d.ts" */
// deno-lint-ignore-file
// @generated by tools/build_wasm.ts — do not edit manually.

${rewrittenEmJs}

const __WASM_GZ_B64_CHUNKS = [
${chunks.join(",\n")}
];

function __decodeBase64(b64) {
  const binary = atob(b64);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) {
    bytes[i] = binary.charCodeAt(i);
  }
  return bytes;
}

async function __gunzip(gzBytes) {
  const stream = new Blob([gzBytes]).stream().pipeThrough(
    new DecompressionStream("gzip"),
  );
  const buf = await new Response(stream).arrayBuffer();
  return new Uint8Array(buf);
}

let __modulePromise = null;

export function instantiate() {
  if (!__modulePromise) {
    __modulePromise = (async () => {
      if (typeof globalThis.crypto === "undefined") {
        const nodeCrypto = await import("node:crypto");
        Object.defineProperty(globalThis, "crypto", {
          value: nodeCrypto.webcrypto,
          configurable: true,
        });
      }
      const gz = __decodeBase64(__WASM_GZ_B64_CHUNKS.join(""));
      const wasmBinary = await __gunzip(gz);
      return await __createEmscriptenModule({ wasmBinary });
    })();
  }
  return __modulePromise;
}

export default instantiate;
`;

  const bundleDts =
    `// @generated by tools/build_wasm.ts — do not edit manually.

export interface LambdaPdfWasmModule {
  readonly HEAPU8: Uint8Array;
  _lambda_pdf_alloc(size: number): number;
  _lambda_pdf_dealloc(ptr: number, size: number): void;
  _lambda_pdf_render(reqPtr: number, reqLen: number): number;
  _lambda_pdf_result_ptr(): number;
  _lambda_pdf_result_len(): number;
  _lambda_pdf_error_ptr(): number;
  _lambda_pdf_error_len(): number;
  _lambda_pdf_clear(): void;
}

export function instantiate(): Promise<LambdaPdfWasmModule>;
export default instantiate;
`;

  await Deno.mkdir(out, { recursive: true });
  const outJsPath = `${out}/lambda_pdf_wasm.mjs`;
  const outDtsPath = `${out}/lambda_pdf_wasm.d.ts`;
  await Deno.writeTextFile(outJsPath, bundleJs);
  await Deno.writeTextFile(outDtsPath, bundleDts);

  const outBytes = new TextEncoder().encode(bundleJs).length;
  console.log(
    `Build complete:\n` +
      `  raw wasm:       ${(wasmBytes.length / 1024 / 1024).toFixed(2)} MB\n` +
      `  gzipped wasm:   ${(wasmGz.length / 1024 / 1024).toFixed(2)} MB\n` +
      `  inline ESM js:  ${
        (outBytes / 1024 / 1024).toFixed(2)
      } MB (${outJsPath})`,
  );

  if (outBytes > MAX_PACKAGE_BYTES) {
    throw new Error(
      `Bundle size ${
        (outBytes / 1024 / 1024).toFixed(2)
      } MB exceeds safety cap of ${
        (MAX_PACKAGE_BYTES / 1024 / 1024).toFixed(0)
      } MB (JSR limit is 20 MB).`,
    );
  }
}

await main();
