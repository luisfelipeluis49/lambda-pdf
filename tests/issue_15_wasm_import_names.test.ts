/**
 * Regression tests for issue #15: publishing to JSR renames the import modules
 * inside `lambda_pdf_wasm.wasm` (`env` -> `./env`), so every loader path must
 * instantiate both the binary we build and the renamed one users download.
 */

import assert from "node:assert/strict";
// deno-lint-ignore no-import-prefix
import { build, stop } from "npm:esbuild@0.25";
// deno-lint-ignore no-import-prefix
import { Miniflare } from "npm:miniflare@3";
import { addJsrImportAliases } from "../tools/build_wasm.ts";

const INLINE_GLUE = "lambda_pdf_wasm.mjs";
const RUNTIME_GLUE = "lambda_pdf_wasm_runtime.mjs";
const FULL_WASM = "lambda_pdf_wasm.wasm";
const LITE_WASM = "lambda_pdf_wasm_lite.wasm";

const ORIGINAL_MODULES = ["env", "wasi_snapshot_preview1"];
const RENAMED_MODULES = ["./env", "./wasi_snapshot_preview1"];

function encodeUleb128(value: number): number[] {
  const out: number[] = [];
  do {
    const low = value & 0x7f;
    value >>>= 7;
    out.push(value === 0 ? low : low | 0x80);
  } while (value !== 0);
  return out;
}

/** Prefixes every import module name with `./`, as publishing to JSR does. */
function renameImportModules(wasm: Uint8Array): Uint8Array<ArrayBuffer> {
  let offset = 8; // Skip the `\0asm` magic and version.
  const readUleb128 = (): number => {
    let result = 0;
    let shift = 0;
    while (true) {
      const byte = wasm[offset++];
      result += (byte & 0x7f) * 2 ** shift;
      if ((byte & 0x80) === 0) return result;
      shift += 7;
    }
  };

  while (offset < wasm.length) {
    const sectionStart = offset;
    const sectionId = wasm[offset++];
    const sectionSize = readUleb128();
    const sectionEnd = offset + sectionSize;
    if (sectionId !== 2) {
      offset = sectionEnd;
      continue;
    }

    const importCount = readUleb128();
    const body = encodeUleb128(importCount);
    for (let i = 0; i < importCount; i++) {
      const moduleLen = readUleb128();
      const moduleName = wasm.subarray(offset, offset + moduleLen);
      offset += moduleLen;
      const restStart = offset;
      const fieldLen = readUleb128(); // Moves `offset`, so read it first.
      offset += fieldLen;
      const kind = wasm[offset++];
      assert.equal(kind, 0, `Import #${i} is not a function import`);
      readUleb128(); // Function type index.
      body.push(
        ...encodeUleb128(moduleLen + 2),
        0x2e, // "."
        0x2f, // "/"
        ...moduleName,
        ...wasm.subarray(restStart, offset),
      );
    }
    assert.equal(offset, sectionEnd, "Import section was not fully parsed");

    const section = [sectionId, ...encodeUleb128(body.length), ...body];
    const out = new Uint8Array(
      sectionStart + section.length + (wasm.length - sectionEnd),
    );
    out.set(wasm.subarray(0, sectionStart));
    out.set(section, sectionStart);
    out.set(wasm.subarray(sectionEnd), sectionStart + section.length);
    return out;
  }
  throw new Error("WebAssembly binary has no import section");
}

async function readWasmIfBuilt(
  name: string,
): Promise<Uint8Array<ArrayBuffer> | null> {
  try {
    return await Deno.readFile(`_wasm/${name}`);
  } catch (err) {
    if (err instanceof Deno.errors.NotFound) return null;
    throw err;
  }
}

/** Bundles an entrypoint, leaving imports of the generated `_wasm/` glue alone. */
async function bundleEntrypoint(entry: string): Promise<string> {
  const result = await build({
    entryPoints: [entry],
    bundle: true,
    format: "esm",
    platform: "neutral",
    target: "es2022",
    external: ["./_wasm/*", "../_wasm/*"],
    write: false,
  });
  return result.outputFiles[0].text;
}

// Renders in Node.js while recording what each WebAssembly.instantiate() call
// needed and which of those imports the loader failed to provide.
const NODE_PROBE = `
const calls = [];
const instantiate = WebAssembly.instantiate;
WebAssembly.instantiate = (module, imports) => {
  const needed = WebAssembly.Module.imports(module);
  calls.push({
    modules: [...new Set(needed.map((i) => i.module))].sort(),
    missing: needed
      .filter((i) => typeof imports[i.module]?.[i.name] !== i.kind)
      .map((i) => i.module + "." + i.name),
  });
  return instantiate.call(WebAssembly, module, imports);
};
let pdf;
if (process.argv[2] === "workers") {
  // Edge runtimes always have WebCrypto; Node.js 18 does not expose it.
  globalThis.crypto ??= (await import("node:crypto")).webcrypto;
  const { readFile } = await import("node:fs/promises");
  const workers = await import("./src/workers.mjs");
  const bytes = await readFile(new URL("./_wasm/${FULL_WASM}", import.meta.url));
  workers.init(new WebAssembly.Module(bytes));
  pdf = workers.pdf;
} else {
  pdf = (await import("./src/mod.mjs")).pdf;
}
let error = null;
let output = "";
try {
  output = Buffer.from(await pdf("<h1>Issue 15</h1>")).toString("latin1");
} catch (err) {
  error = String(err);
}
console.log(JSON.stringify({
  calls,
  error,
  isPdf: output.startsWith("%PDF-") && output.trimEnd().endsWith("%%EOF"),
}));
`;

interface ProbeResult {
  calls: { modules: string[]; missing: string[] }[];
  error: string | null;
  isPdf: boolean;
}

interface LoaderCase {
  label: string;
  entry: "mod" | "workers";
  /**
   * The only glue files present, so that a failing loader path cannot be hidden
   * by `src/wasm.ts` silently falling back to another one.
   */
  glue: string[];
  wasm: Uint8Array | null;
  expectedModules: string[];
}

async function runInNode(testCase: LoaderCase): Promise<ProbeResult> {
  const dir = await Deno.makeTempDir({ prefix: "lambda_pdf_issue_15_" });
  try {
    await Deno.mkdir(`${dir}/_wasm`);
    await Deno.mkdir(`${dir}/src`);
    for (const file of testCase.glue) {
      await Deno.copyFile(`_wasm/${file}`, `${dir}/_wasm/${file}`);
    }
    if (testCase.wasm !== null) {
      await Deno.writeFile(`${dir}/_wasm/${FULL_WASM}`, testCase.wasm);
    }
    const source = await bundleEntrypoint(`${testCase.entry}.ts`);
    await Deno.writeTextFile(
      `${dir}/src/${testCase.entry}.mjs`,
      // `workers.ts` sits at the package root, one level above `src/`.
      source.replaceAll('"./_wasm/', '"../_wasm/'),
    );
    await Deno.writeTextFile(`${dir}/probe.mjs`, NODE_PROBE);

    const { code, stdout, stderr } = await new Deno.Command("node", {
      args: [`${dir}/probe.mjs`, testCase.entry],
      stdout: "piped",
      stderr: "piped",
    }).output();
    assert.equal(code, 0, new TextDecoder().decode(stderr));
    return JSON.parse(new TextDecoder().decode(stdout)) as ProbeResult;
  } finally {
    await Deno.remove(dir, { recursive: true });
  }
}

const fullWasm = await Deno.readFile(`_wasm/${FULL_WASM}`);
const renamedFullWasm = renameImportModules(fullWasm);
const liteWasm = await readWasmIfBuilt(LITE_WASM);

const LOADER_CASES: LoaderCase[] = [
  { name: "built .wasm", wasm: fullWasm, expectedModules: ORIGINAL_MODULES },
  {
    name: "JSR-renamed .wasm",
    wasm: renamedFullWasm,
    expectedModules: RENAMED_MODULES,
  },
].flatMap(({ name, wasm, expectedModules }): LoaderCase[] => [
  {
    label: `src/wasm.ts disk loader, ${name}`,
    entry: "mod",
    glue: [RUNTIME_GLUE],
    wasm,
    expectedModules,
  },
  {
    label: `inline bundle beside ${name}`,
    entry: "mod",
    glue: [INLINE_GLUE],
    wasm,
    expectedModules,
  },
  {
    label: `workers.ts init(), ${name}`,
    entry: "workers",
    glue: [RUNTIME_GLUE],
    wasm,
    expectedModules,
  },
]);
LOADER_CASES.push({
  label: "inline bundle with its embedded copy",
  entry: "mod",
  glue: [INLINE_GLUE],
  wasm: null,
  expectedModules: ORIGINAL_MODULES,
});
if (liteWasm !== null) {
  LOADER_CASES.push({
    label: "workers.ts init(), JSR-renamed lite .wasm",
    entry: "workers",
    glue: [RUNTIME_GLUE],
    wasm: renameImportModules(liteWasm),
    expectedModules: RENAMED_MODULES,
  });
}

Deno.test("issue #15: renaming import modules yields the names seen on JSR", () => {
  const before = WebAssembly.Module.imports(new WebAssembly.Module(fullWasm));
  const after = WebAssembly.Module.imports(
    new WebAssembly.Module(renamedFullWasm),
  );
  assert.ok(before.length > 0);
  assert.deepEqual(
    after,
    before.map((i) => ({ ...i, module: `./${i.module}` })),
  );
});

// esbuild keeps a child process alive between builds, and Miniflare owns
// workerd; both are shut down explicitly, outside what Deno's sanitizers track.
const sanitizers = { sanitizeOps: false, sanitizeResources: false };

Deno.test({
  name: "issue #15: every loader path renders in Node.js",
  ...sanitizers,
  async fn(t) {
    try {
      for (const testCase of LOADER_CASES) {
        await t.step({
          name: testCase.label,
          ...sanitizers,
          async fn() {
            const result = await runInNode(testCase);
            assert.deepEqual(result, {
              calls: [{ modules: testCase.expectedModules, missing: [] }],
              error: null,
              isPdf: true,
            });
          },
        });
      }
    } finally {
      await stop();
    }
  },
});

Deno.test({
  name: "issue #15: JSR-renamed .wasm renders in Cloudflare workerd",
  ...sanitizers,
  async fn() {
    let mf: Miniflare | undefined;
    try {
      const workersJs = await bundleEntrypoint("workers.ts");
      mf = new Miniflare({
        compatibilityDate: "2025-07-01",
        compatibilityFlags: [],
        modules: [
          {
            type: "ESModule",
            path: "worker.mjs",
            contents: `
import wasm from "./${FULL_WASM}";
import { init, pdf } from "./workers.mjs";
init(wasm);
export default {
  async fetch() {
    const modules = WebAssembly.Module.imports(wasm).map((i) => i.module);
    try {
      return new Response(await pdf("<h1>Issue 15</h1>"), {
        headers: { "x-import-modules": [...new Set(modules)].sort().join() },
      });
    } catch (err) {
      return new Response(String(err), { status: 500 });
    }
  },
};`,
          },
          { type: "ESModule", path: "workers.mjs", contents: workersJs },
          {
            type: "ESModule",
            path: `_wasm/${RUNTIME_GLUE}`,
            contents: await Deno.readTextFile(`_wasm/${RUNTIME_GLUE}`),
          },
          {
            type: "CompiledWasm",
            path: FULL_WASM,
            contents: renamedFullWasm,
          },
        ],
      });
      const res = await mf.dispatchFetch("http://worker.local/");
      const body = new TextDecoder("latin1").decode(await res.arrayBuffer());
      assert.equal(res.status, 200, body);
      assert.equal(
        res.headers.get("x-import-modules"),
        RENAMED_MODULES.join(),
      );
      assert.ok(body.startsWith("%PDF-"));
    } finally {
      await mf?.dispose();
      await stop();
    }
  },
});

Deno.test("issue #15: build step adds the aliases or fails", () => {
  const expected =
    'return{env:wasmImports,wasi_snapshot_preview1:wasmImports,"./env":wasmImports,"./wasi_snapshot_preview1":wasmImports}';
  // Release (minified) and --debug (unminified) Emscripten output.
  for (
    const glue of [
      "return{env:wasmImports,wasi_snapshot_preview1:wasmImports}",
      "return {\n    'env': wasmImports,\n    'wasi_snapshot_preview1': wasmImports,\n  }",
    ]
  ) {
    assert.equal(
      addJsrImportAliases(`function f(){${glue}}`),
      `function f(){${expected}}`,
    );
  }
  assert.throws(
    () => addJsrImportAliases("return{a:wasmImports}"),
    /found 0/,
  );
  assert.throws(() => addJsrImportAliases(expected), /found 0/);
});
