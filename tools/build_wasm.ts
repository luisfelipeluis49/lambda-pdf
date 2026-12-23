#!/usr/bin/env -S deno run -A
/**
 * Build pipeline for `@pdfs/lambda-pdf`.
 *
 * Compiles `rs_lib` (`lambda_pdf_wasm` bin) to `wasm32-unknown-emscripten` using
 * `tools/emcc-linker.sh`, deflate-raw compresses the `.wasm` binary, and emits a
 * single self-contained ESM bundle `_wasm/lambda_pdf_wasm.mjs` (+ `.d.ts`) that
 * runs identically in Deno, Node.js 18+, AWS Lambda, Bun, and Web Workers.
 */

import { deflateRawSync, gzipSync } from "node:zlib";

const MAX_PACKAGE_BYTES = 18 * 1024 * 1024; // 18 MB safety ceiling under JSR's 20 MB cap
const MAX_WASM_FUNC_BYTES = 120 * 1024; // 120 KB CI guard against monster functions
// Budgets for the uncompressed `.wasm`, a little above today's size. They are not platform limits
// (Cloudflare Workers allows 64 MiB): every MiB costs start-up time and memory in a 128 MB
// isolate or Lambda, so growth should be a decision.
const MAX_WASM_BYTES = Math.floor(7.75 * 1024 * 1024);
const MAX_LITE_WASM_BYTES = Math.floor(6.85 * 1024 * 1024);
const CHUNK_SIZE = 65_536; // Exact multiple of 4 base64 chars (49,152 raw bytes per full chunk)

function parseArgs(
  args: string[],
): { debug: boolean; lite: boolean; out: string } {
  let debug = false;
  let lite = false;
  let out = "_wasm";
  for (let i = 0; i < args.length; i++) {
    if (args[i] === "--debug") debug = true;
    else if (args[i] === "--lite") lite = true;
    else if (args[i] === "--out" && args[i + 1]) out = args[++i];
  }
  return { debug, lite, out };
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

interface WasmCodeStats {
  funcCount: number;
  maxFuncBytes: number;
  maxFuncIndex: number;
}

function readUleb128(bytes: Uint8Array, state: { offset: number }): number {
  let result = 0;
  let shift = 0;
  while (state.offset < bytes.length) {
    const byte = bytes[state.offset++];
    result += (byte & 0x7f) * (2 ** shift);
    if ((byte & 0x80) === 0) {
      return result;
    }
    shift += 7;
    if (shift > 35) {
      throw new Error("Invalid LEB128 integer in WebAssembly binary.");
    }
  }
  throw new Error("Unexpected EOF while reading LEB128 in WebAssembly binary.");
}

function inspectWasmCodeSection(wasmBytes: Uint8Array): WasmCodeStats {
  if (
    wasmBytes.length < 8 ||
    wasmBytes[0] !== 0x00 ||
    wasmBytes[1] !== 0x61 ||
    wasmBytes[2] !== 0x73 ||
    wasmBytes[3] !== 0x6d
  ) {
    throw new Error(
      "Invalid WebAssembly binary header (missing \\0asm magic).",
    );
  }

  const state = { offset: 8 };
  while (state.offset < wasmBytes.length) {
    const sectionId = wasmBytes[state.offset++];
    const sectionSize = readUleb128(wasmBytes, state);
    const sectionEnd = state.offset + sectionSize;
    if (sectionEnd > wasmBytes.length) {
      throw new Error(
        `Truncated WebAssembly section ${sectionId} (ends at ${sectionEnd}, file is ${wasmBytes.length} bytes).`,
      );
    }

    if (sectionId === 10) {
      const funcCount = readUleb128(wasmBytes, state);
      let maxFuncBytes = 0;
      let maxFuncIndex = -1;
      for (let i = 0; i < funcCount; i++) {
        const bodySize = readUleb128(wasmBytes, state);
        if (bodySize > maxFuncBytes) {
          maxFuncBytes = bodySize;
          maxFuncIndex = i;
        }
        state.offset += bodySize;
        if (state.offset > sectionEnd) {
          throw new Error(
            `Truncated WebAssembly function body #${i} in code section.`,
          );
        }
      }
      return { funcCount, maxFuncBytes, maxFuncIndex };
    }

    state.offset = sectionEnd;
  }

  return { funcCount: 0, maxFuncBytes: 0, maxFuncIndex: -1 };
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

/**
 * Makes the Emscripten glue offer its import object under both the original
 * module names (`env`, `wasi_snapshot_preview1`) and their `./` forms.
 *
 * Publishing to JSR rewrites the import module names inside `.wasm` files as if
 * they were relative specifiers (`env` -> `./env`), so the binary that users
 * download asks for different names than the one built here (issue #15).
 *
 * @throws {Error} If the glue does not contain exactly one known import object.
 */
export function addJsrImportAliases(emJs: string): string {
  // Quotes, whitespace, and the trailing comma vary with Emscripten's -O level.
  const importObject =
    /return\s*\{\s*(["']?)env\1\s*:\s*wasmImports\s*,\s*(["']?)wasi_snapshot_preview1\2\s*:\s*wasmImports\s*,?\s*\}/g;
  const matchCount = emJs.match(importObject)?.length ?? 0;
  if (matchCount !== 1) {
    throw new Error(
      `Expected exactly one { env, wasi_snapshot_preview1 } import object in Emscripten JS output, found ${matchCount}.`,
    );
  }
  return emJs.replace(
    importObject,
    'return{env:wasmImports,wasi_snapshot_preview1:wasmImports,"./env":wasmImports,"./wasi_snapshot_preview1":wasmImports}',
  );
}

/**
 * Lets the host cap the memory of one render through `Module.maxMemoryBytes`, and
 * tells it through `Module.memoryDenied` that the engine did not get what it
 * asked for (because of the cap, or because the platform refused).
 */
export function addMemoryLimit(emJs: string): string {
  const replaceOnce = (js: string, pattern: RegExp, to: string): string => {
    const matchCount = js.match(pattern)?.length ?? 0;
    if (matchCount !== 1) {
      throw new Error(
        `Expected exactly one ${pattern} in Emscripten JS output, found ${matchCount}.`,
      );
    }
    return js.replace(pattern, to);
  };
  const capped = replaceOnce(
    emJs,
    /getHeapMax\s*=\s*\(\)\s*=>\s*(\d+)\s*;/g,
    // Memory grows in pages of 64 KiB, rounded up.
    'getHeapMax=()=>Math.min($1,Math.floor((Module["maxMemoryBytes"]??$1)/65536)*65536);',
  );
  // The host gets an error for a refused allocation, so the engine need not log it.
  const quiet = replaceOnce(
    capped,
    /if\s*\(\s*Module\["printErr"\]\s*\)\s*err\s*=\s*Module\["printErr"\];?/g,
    '{const log=Module["printErr"]||err;err=(...args)=>{Module["memoryDenied"]||log(...args)}}',
  );
  return replaceOnce(
    quiet,
    /(["']?)\bemscripten_resize_heap\1\s*:\s*_emscripten_resize_heap\b/g,
    'emscripten_resize_heap:size=>_emscripten_resize_heap(size)||(Module["memoryDenied"]=true,false)',
  );
}

function checkWasmSize(bytes: number, budget: number): void {
  if (bytes > budget) {
    const mib = (n: number): string => (n / 1024 / 1024).toFixed(2);
    throw new Error(
      `The .wasm is ${mib(bytes)} MiB, over its ${
        mib(budget)
      } MiB size budget.`,
    );
  }
}

async function main(): Promise<void> {
  const { debug, lite, out } = parseArgs(Deno.args);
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
    "_lambda_pdf_warnings_ptr",
    "_lambda_pdf_warnings_len",
    "_lambda_pdf_clear",
    "_malloc",
    "_free",
  ].join(",");

  const rustflagsList = [
    "-C",
    "panic=abort",
    "-C",
    `linker=${linkerPath}`,
    "-C",
    "target-feature=+simd128,+bulk-memory,+nontrapping-fptoint",
    "-C",
    debug ? "link-arg=-O1" : "link-arg=-O2",
    "-C",
    "link-arg=-msimd128",
    "-C",
    "link-arg=-mbulk-memory",
    "-C",
    "link-arg=-mnontrapping-fptoint",
    "-C",
    "link-arg=-sMODULARIZE=1",
    "-C",
    "link-arg=-sEXPORT_ES6=1",
    "-C",
    "link-arg=-sINITIAL_MEMORY=8388608",
    "-C",
    "link-arg=-sALLOW_MEMORY_GROWTH=1",
    "-C",
    // The default step of 20% can leave more than 20 MB unused in a 128 MB isolate.
    "link-arg=-sMEMORY_GROWTH_GEOMETRIC_STEP=0.05",
    "-C",
    // Layout recurses once per DOM level, up to MAX_DOM_DEPTH (512) in html.rs. An overflow is
    // not trapped: it silently corrupts static data. Untouched stack pages cost no real memory.
    "link-arg=-sSTACK_SIZE=4194304",
    "-C",
    "link-arg=-sENVIRONMENT=web",
    "-C",
    "link-arg=-sNO_FILESYSTEM=1",
    "-C",
    `link-arg=-sEXPORTED_FUNCTIONS=${exportedFunctions}`,
    "-C",
    "link-arg=-sEXPORTED_RUNTIME_METHODS=HEAPU8",
  ];
  if (!debug) {
    rustflagsList.push(
      "-C",
      "link-arg=-sBINARYEN_EXTRA_PASSES=--one-caller-inline-max-function-size=1200",
    );
  }
  const rustflags = rustflagsList.join(" ");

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
  if (lite) {
    cargoArgs.push("--features", "lite-fonts");
    if (!debug) {
      cargoArgs.push("--config", 'profile.release.opt-level="z"');
    }
  }

  await runCmd(cargoArgs, env);

  const targetDir = `target/wasm32-unknown-emscripten/${profile}`;
  const emJsPath = `${targetDir}/lambda_pdf_wasm.js`;
  const emWasmPath = `${targetDir}/lambda_pdf_wasm.wasm`;

  if (!debug && lite) {
    const wasmOptBin = env.EMSDK
      ? `${env.EMSDK}/upstream/bin/wasm-opt`
      : "wasm-opt";
    try {
      await Deno.stat(wasmOptBin);
      await runCmd(
        [
          wasmOptBin,
          "-Oz",
          "--merge-similar-functions",
          "--strip-debug",
          "--strip-producers",
          "--vacuum",
          "--enable-simd",
          "--enable-bulk-memory",
          "--enable-nontrapping-float-to-int",
          "--enable-exception-handling",
          "--one-caller-inline-max-function-size=1200",
          emWasmPath,
          "-o",
          emWasmPath,
        ],
        env,
      );
    } catch {
      // wasm-opt optional if not installed
    }
  }

  const wasmBytes = await Deno.readFile(emWasmPath);

  const codeStats = inspectWasmCodeSection(wasmBytes);
  console.log(
    `  max wasm func: ${(codeStats.maxFuncBytes / 1024).toFixed(1)} KB` +
      ` (${codeStats.funcCount} functions, max idx #${codeStats.maxFuncIndex})`,
  );
  if (!debug && codeStats.maxFuncBytes > MAX_WASM_FUNC_BYTES) {
    throw new Error(
      `Largest Wasm function body (#${codeStats.maxFuncIndex}) is ${
        (codeStats.maxFuncBytes / 1024).toFixed(1)
      } KB, exceeding the ${
        (MAX_WASM_FUNC_BYTES / 1024).toFixed(0)
      } KB release guard limit.`,
    );
  }

  if (lite) {
    await Deno.mkdir(out, { recursive: true });
    const outLiteWasmPath = `${out}/lambda_pdf_wasm_lite.wasm`;
    await Deno.writeFile(outLiteWasmPath, wasmBytes);

    const wasmGzBytes = gzipSync(wasmBytes, { level: 9 }).byteLength;
    console.log(
      `Lite Wasm build complete:\n` +
        `  raw lite wasm:     ${
          (wasmBytes.length / 1024 / 1024).toFixed(2)
        } MB (${outLiteWasmPath})\n` +
        `  gzipped lite wasm: ${(wasmGzBytes / 1024 / 1024).toFixed(3)} MiB\n` +
        `  max wasm func:     ${(codeStats.maxFuncBytes / 1024).toFixed(1)} KB`,
    );

    if (!debug) checkWasmSize(wasmBytes.byteLength, MAX_LITE_WASM_BYTES);
    return;
  }

  if (!debug) checkWasmSize(wasmBytes.byteLength, MAX_WASM_BYTES);

  const emJsRaw = await Deno.readTextFile(emJsPath);

  const wasmCompressedBuf = deflateRawSync(wasmBytes, { level: 9 });
  const wasmCompressed = new Uint8Array(
    wasmCompressedBuf.buffer,
    wasmCompressedBuf.byteOffset,
    wasmCompressedBuf.byteLength,
  );
  const wasmB64 = bytesToBase64(wasmCompressed);

  // Rewrite Emscripten's `export default Module;` into a local const and strip
  // `import.meta.url` lookups (dead code because we always pass `instantiateWasm`)
  // so Cloudflare Workers / esbuild bundles cleanly with zero warnings.
  const rewrittenEmJs = addMemoryLimit(addJsrImportAliases(emJsRaw))
    .replace(
      /export\s+default\s+Module\s*;?/,
      "const __createEmscriptenModule = Module;",
    )
    .replace(
      /var\s+_scriptName\s*=\s*import\.meta\.url\s*;/,
      'var _scriptName="";',
    )
    .replace(
      /new\s+URL\("lambda_pdf_wasm\.wasm",\s*import\.meta\.url\)\.href/,
      '""',
    );
  if (!rewrittenEmJs.includes("const __createEmscriptenModule = Module;")) {
    throw new Error(
      "Could not locate `export default Module;` in Emscripten JS output.",
    );
  }

  // Split base64 into 64 KB chunks (exact multiple of 4 chars -> 49,152 raw bytes per full chunk).
  const chunks: string[] = [];
  for (let i = 0; i < wasmB64.length; i += CHUNK_SIZE) {
    chunks.push(JSON.stringify(wasmB64.slice(i, i + CHUNK_SIZE)));
  }

  const bundleJs = `/* @ts-self-types="./lambda_pdf_wasm.d.ts" */
// deno-lint-ignore-file
// @generated by tools/build_wasm.ts — do not edit manually.

${rewrittenEmJs}

const __WASM_RAW_LEN = ${wasmCompressed.byteLength};
const __WASM_GZ_B64_CHUNKS = [
${chunks.join(",\n")}
];

function __decodeBase64Chunks(chunks, totalLen) {
  if (typeof globalThis.Buffer === "function") {
    const out = globalThis.Buffer.allocUnsafe(totalLen);
    let off = 0;
    for (let i = 0; i < chunks.length; i++) {
      const chunk = chunks[i];
      chunks[i] = "";
      off += out.write(chunk, off, "base64");
    }
    chunks.length = 0;
    return new Uint8Array(out.buffer, out.byteOffset, off);
  }
  if (typeof Uint8Array.prototype.setFromBase64 === "function") {
    const out = new Uint8Array(totalLen);
    let off = 0;
    for (let i = 0; i < chunks.length; i++) {
      const chunk = chunks[i];
      chunks[i] = "";
      const { written } = out.subarray(off).setFromBase64(chunk);
      off += written;
    }
    chunks.length = 0;
    return off === totalLen ? out : out.subarray(0, off);
  }
  const lut = new Uint8Array(128);
  const alphabet =
    "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
  for (let i = 0; i < 64; i++) {
    lut[alphabet.charCodeAt(i)] = i;
  }
  const out = new Uint8Array(totalLen);
  let off = 0;
  for (let i = 0; i < chunks.length; i++) {
    const chunk = chunks[i];
    chunks[i] = "";
    const len = chunk.length;
    for (let j = 0; j < len; j += 4) {
      const a = lut[chunk.charCodeAt(j)];
      const b = lut[chunk.charCodeAt(j + 1)];
      const c2 = chunk.charCodeAt(j + 2);
      const c3 = chunk.charCodeAt(j + 3);
      out[off++] = (a << 2) | (b >> 4);
      if (j + 2 < len && c2 !== 61) {
        const c = lut[c2];
        out[off++] = ((b & 15) << 4) | (c >> 2);
        if (j + 3 < len && c3 !== 61) {
          out[off++] = ((c & 3) << 6) | lut[c3];
        }
      }
    }
  }
  chunks.length = 0;
  return off === totalLen ? out : out.subarray(0, off);
}

async function __inflateRaw(compressed) {
  if (typeof globalThis.process?.versions?.node === "string") {
    try {
      const zlibSpec = "node:" + "zlib";
      const zlib = await import(zlibSpec);
      const out = zlib.inflateRawSync(compressed);
      return new Uint8Array(out.buffer, out.byteOffset, out.byteLength);
    } catch {
      // Fall back to DecompressionStream in edge runtimes without node:zlib.
    }
  }
  const stream = new Blob([compressed]).stream().pipeThrough(
    new DecompressionStream("deflate-raw"),
  );
  const buf = await new Response(stream).arrayBuffer();
  return new Uint8Array(buf);
}

let __compiledModule = null;
let __compilePromise = null;
let __modulePromise = null;

function __getCompiledModule() {
  if (__compiledModule) {
    return Promise.resolve(__compiledModule);
  }
  if (!__compilePromise) {
    __compilePromise = (async () => {
      let wasmBytes = null;
      if (
        typeof import.meta?.url === "string" &&
        import.meta.url.startsWith("file:")
      ) {
        try {
          const wasmUrl = new URL("./lambda_pdf_wasm.wasm", import.meta.url);
          if (typeof globalThis.Deno?.readFile === "function") {
            wasmBytes = await globalThis.Deno.readFile(wasmUrl);
          } else if (typeof globalThis.process?.versions?.node === "string") {
            const fsSpec = "node:" + "fs/promises";
            const fs = await import(fsSpec);
            wasmBytes = await fs.readFile(wasmUrl);
          }
          if (wasmBytes) {
            for (let i = 0; i < __WASM_GZ_B64_CHUNKS.length; i++) {
              __WASM_GZ_B64_CHUNKS[i] = "";
            }
            __WASM_GZ_B64_CHUNKS.length = 0;
          }
        } catch {
          // Bundled single-file deployment without adjacent .wasm: fall back to inline chunks.
        }
      }
      if (!wasmBytes) {
        const compressed = __decodeBase64Chunks(
          __WASM_GZ_B64_CHUNKS,
          __WASM_RAW_LEN,
        );
        wasmBytes = await __inflateRaw(compressed);
      }
      const mod = await WebAssembly.compile(wasmBytes);
      __compiledModule = mod;
      return mod;
    })().catch((err) => {
      __compilePromise = null;
      throw err;
    });
  }
  return __compilePromise;
}

export function instantiate(forceFresh = false) {
  if (forceFresh) {
    __modulePromise = null;
  }
  if (!__modulePromise) {
    const promise = (async () => {
      if (typeof globalThis.crypto === "undefined") {
        const cryptoSpec = "node:" + "crypto";
        const nodeCrypto = await import(cryptoSpec);
        Object.defineProperty(globalThis, "crypto", {
          value: nodeCrypto.webcrypto,
          configurable: true,
        });
      }
      const compiledModule = await __getCompiledModule();
      return await new Promise((resolve, reject) => {
        __createEmscriptenModule({
          instantiateWasm(imports, successCallback) {
            WebAssembly.instantiate(compiledModule, imports).then(
              (instance) => successCallback(instance),
              (err) => reject(err),
            );
            return {};
          },
        }).then(resolve, reject);
      });
    })().catch((err) => {
      if (__modulePromise === promise) {
        __modulePromise = null;
      }
      throw err;
    });
    __modulePromise = promise;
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
  /** Absent in older engine builds. */
  _lambda_pdf_warnings_ptr?(): number;
  /** Absent in older engine builds. */
  _lambda_pdf_warnings_len?(): number;
  _lambda_pdf_clear(): void;
}

export function instantiate(forceFresh?: boolean): Promise<LambdaPdfWasmModule>;
export default instantiate;
`;

  const runtimeJs = `/* @ts-self-types="./lambda_pdf_wasm_runtime.d.ts" */
// deno-lint-ignore-file
// @generated by tools/build_wasm.ts — do not edit manually.
// Lightweight Emscripten runtime glue for Cloudflare Workers & edge runtimes
// that supply a pre-compiled static WebAssembly.Module (zero inline base64,
// zero dynamic WebAssembly.compile, zero node:* imports).

${rewrittenEmJs}

let __cachedSourceModule = null;
let __cachedInstancePromise = null;

export function instantiateFromModule(wasmModule, forceFresh = false) {
  if (!(wasmModule instanceof WebAssembly.Module)) {
    return Promise.reject(
      new TypeError(
        "Expected a pre-compiled WebAssembly.Module. In Cloudflare Workers, import the .wasm file statically and pass it to init(wasmModule).",
      ),
    );
  }
  if (forceFresh || __cachedSourceModule !== wasmModule) {
    __cachedSourceModule = wasmModule;
    __cachedInstancePromise = null;
  }
  if (!__cachedInstancePromise) {
    const promise = new Promise((resolve, reject) => {
      __createEmscriptenModule({
        instantiateWasm(imports, successCallback) {
          WebAssembly.instantiate(wasmModule, imports).then(
            (instance) => successCallback(instance),
            (err) => reject(err),
          );
          return {};
        },
      }).then(resolve, reject);
    }).catch((err) => {
      if (__cachedInstancePromise === promise) {
        __cachedInstancePromise = null;
      }
      throw err;
    });
    __cachedInstancePromise = promise;
  }
  return __cachedInstancePromise;
}

export default instantiateFromModule;
`;

  const runtimeDts =
    `// @generated by tools/build_wasm.ts — do not edit manually.

import type { LambdaPdfWasmModule } from "./lambda_pdf_wasm.d.ts";

export type { LambdaPdfWasmModule };
export function instantiateFromModule(
  wasmModule: WebAssembly.Module,
  forceFresh?: boolean,
): Promise<LambdaPdfWasmModule>;
export default instantiateFromModule;
`;

  await Deno.mkdir(out, { recursive: true });
  const outJsPath = `${out}/lambda_pdf_wasm.mjs`;
  const outDtsPath = `${out}/lambda_pdf_wasm.d.ts`;
  const outRuntimeJsPath = `${out}/lambda_pdf_wasm_runtime.mjs`;
  const outRuntimeDtsPath = `${out}/lambda_pdf_wasm_runtime.d.ts`;
  const outWasmPath = `${out}/lambda_pdf_wasm.wasm`;
  await Deno.writeTextFile(outJsPath, bundleJs);
  await Deno.writeTextFile(outDtsPath, bundleDts);
  await Deno.writeTextFile(outRuntimeJsPath, runtimeJs);
  await Deno.writeTextFile(outRuntimeDtsPath, runtimeDts);
  await Deno.writeFile(outWasmPath, wasmBytes);

  const outBytes = new TextEncoder().encode(bundleJs).length;
  const runtimeBytes = new TextEncoder().encode(runtimeJs).length;
  const wasmGzBytes = gzipSync(wasmBytes, { level: 9 }).byteLength;
  const totalJsrWasmBytes = outBytes + runtimeBytes + wasmBytes.byteLength;
  console.log(
    `Build complete:\n` +
      `  raw wasm:         ${
        (wasmBytes.length / 1024 / 1024).toFixed(2)
      } MB (${outWasmPath})\n` +
      `  gzipped wasm:     ${(wasmGzBytes / 1024 / 1024).toFixed(3)} MiB\n` +
      `  max wasm func:    ${(codeStats.maxFuncBytes / 1024).toFixed(1)} KB\n` +
      `  deflate-raw wasm: ${
        (wasmCompressed.byteLength / 1024 / 1024).toFixed(2)
      } MB\n` +
      `  workers runtime:  ${
        (runtimeBytes / 1024).toFixed(1)
      } KB (${outRuntimeJsPath})\n` +
      `  inline ESM js:    ${
        (outBytes / 1024 / 1024).toFixed(2)
      } MB (${outJsPath})\n` +
      `  total JSR _wasm:  ${(totalJsrWasmBytes / 1024 / 1024).toFixed(2)} MB`,
  );

  if (totalJsrWasmBytes > MAX_PACKAGE_BYTES) {
    throw new Error(
      `Total _wasm artifacts ${
        (totalJsrWasmBytes / 1024 / 1024).toFixed(2)
      } MB exceed safety cap of ${
        (MAX_PACKAGE_BYTES / 1024 / 1024).toFixed(0)
      } MB (JSR limit is 20 MB).`,
    );
  }
}

if (import.meta.main) {
  await main();
}
