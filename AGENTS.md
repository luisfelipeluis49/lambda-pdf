# AGENTS.md — `@pdfs/lambda-pdf`

Lean engineering contract for coding agents working in this repository. Only non-obvious architectural invariants, verification commands, and toolchain gotchas live here.

## Architecture & Invariants

- **Engine:** Pure Rust + Google Skia (`skia-safe` 0.91.0, `features = ["textlayout", "pdf", "binary-cache"]` — `"textlayout"` is required for Skia's HarfBuzz PDF font subsetter!) compiled to `wasm32-unknown-emscripten` (`rs_lib/src/main.rs` -> `lambda_pdf_wasm` bin, `opt-level = 3`, `lto = "fat"`, `+simd128,+bulk-memory,+nontrapping-fptoint`, `-O2` + Binaryen `--one-caller-inline-max-function-size=1200`), bundled by `tools/build_wasm.ts` into:
  1. `_wasm/lambda_pdf_wasm.mjs` + `.d.ts` (~3.89 MB deflate-raw+base64 inline ESM for `mod.ts` — Deno, Node 18+, AWS Lambda, Bun).
  2. `_wasm/lambda_pdf_wasm_runtime.mjs` + `.d.ts` (~20 KB runtime glue only, zero inline base64, zero `node:*`, zero `WebAssembly.compile`) + `_wasm/lambda_pdf_wasm.wasm` (~7.22 MB raw / **2.903 MiB gzipped**, under Cloudflare Workers' 3 MiB Free Plan cap) for `workers.ts` (`@pdfs/lambda-pdf/workers`).
  3. `_wasm/lambda_pdf_wasm_lite.wasm` (`deno task build:lite`, `--features lite-fonts`, ~6.80 MB raw / **2.499 MiB gzipped**, 502 KB CF Free headroom) shipped via the companion npm package (`tools/build_npm.ts`, `dist/npm/`).
  No headless browser, no `wasm-bindgen`, no runtime filesystem or network inside Rust/Wasm (`-sNO_FILESYSTEM=1`).
- **Decoupled Wasm & Native Bridge:** `src/wasm_bridge.ts` holds `registerWasmLoader`, `registerNativeRenderer` (optional native addon hook for `native/` with automatic Wasm fallback), and `renderPdfWasm` with zero static import of `_wasm/lambda_pdf_wasm.mjs` so Wrangler/esbuild tree-shakes away the inline base64 bundle when importing `@pdfs/lambda-pdf/workers`. `src/io.ts` uses an indirect `"node:" + "fs/promises"` dynamic import so Workers builds require zero `nodejs_compat`.
- **Coordinate System:** Skia PDF uses 72 DPI points; CSS/Puppeteer uses 96 DPI pixels. `render.rs` applies `canvas.scale((0.75, 0.75))` immediately after `document.begin_page(...)` so all HTML/CSS/Taffy layout math stays in CSS px.
- **Embedded Fonts & Shaping:** Brotli-11 compressed Sans (Open Sans Regular/Bold/Italic/BoldItalic), Serif (Liberation Serif Regular), and Mono (Liberation Mono Regular) are compiled into the Wasm binary via `include_bytes!` in `rs_lib/src/fonts.rs` and lazily decompressed via `brotli-decompressor` — never rely on `/usr/share/fonts`. Custom fonts support TTF, OTF, WOFF2, and WOFF1 (`wuff`). Plain ASCII LTR runs use the fast `[f32; 95]` advance table; RTL/complex scripts and combining marks route through pure-Rust HarfBuzz (`rustybuzz`) + UAX #9 BiDi (`unicode-bidi`).
- **I/O Boundary:** All filesystem (`path`, `addStyleTag({ path })`, `file://`) and network (`goto`, remote stylesheets/images/fonts) I/O stays in TypeScript (`src/io.ts`, `src/assets.ts`). Rust receives a self-contained JSON `RenderRequest`.
- **JSR Limits & Typing:** Published as `@pdfs/lambda-pdf` on JSR (`exports`: `"."` -> `mod.ts`, `"./workers"` -> `workers.ts`; `_wasm/lambda_pdf_wasm.wasm` shipped via `publish.include`). Hard caps: **20 MB** per-file, total, and gzipped (CI enforces an 18 MB ceiling in `tools/build_wasm.ts` plus a 120 KB max single Wasm function guard). Public TypeScript API (`mod.ts`, `workers.ts`, `src/types.ts`) must pass JSR's **no slow types** check with explicit types on all exports.

## Toolchain & Skia Gotchas

- **Emscripten ABI Pin:** `skia-safe 0.91.0` prebuilt `wasm32-unknown-emscripten` archives require `emsdk 4.0.10` (not Ubuntu's apt `emscripten 3.1.6`) AND `tools/emcc-linker.sh` to strip `-fwasm-exceptions` injected by `rustc 1.93+`, combined with `-C panic=abort`.
- **Skia PDF APIs:**
  - Use `pdf::new_document(&mut vec, Some(&metadata))` (not `DynamicMemoryWStream`).
  - Use `StructureElementNode::append_child(...)` (never `set_child_vector`, which has ownership bugs in `skia-safe 0.91.0`).
  - Pass NUL-terminated bytes (`b"...\\0"`) to `annotate_rect_with_url`, `annotate_named_destination`, and `annotate_link_to_destination`, or Skia emits empty `/URI ()` links.
- **Wasm Memory Views:** Always re-read `mod.HEAPU8` *after* `_lambda_pdf_alloc` and `_lambda_pdf_render` because Emscripten `ALLOW_MEMORY_GROWTH=1` detaches previous `ArrayBuffer` views. Always call `_lambda_pdf_dealloc` + `_lambda_pdf_clear` in `finally`.
- **Puppeteer Defaults:** `printBackground` defaults to `false`; `tagged` defaults to `true`; `page.pdf()` defaults to CSS `@media print` unless `page.emulateMediaType("screen")` was called; `scale` must be in `[0.1, 2.0]`.
- **Node.js 18 Compatibility:** `_wasm/lambda_pdf_wasm.mjs` uses `.mjs` (works in Node without `"type": "module"`) and lazily polyfills `globalThis.crypto` from `node:crypto` when missing.

## Verification Loops (Run Before Finishing)

```sh
cargo test --lib -p lambda_pdf_rs                       # Native Rust unit tests
cargo test --lib -p lambda_pdf_rs --features lite-fonts # Lite-fonts unit tests
cargo check --manifest-path native/Cargo.toml           # Optional native cdylib check
deno task build && deno task build:lite                 # Full + lite .wasm + size/func gates
deno task build:npm && deno task test:npm               # Companion npm package + workerd lite test
deno task check                                         # deno fmt --check, deno lint, deno check
deno task test                                          # Full Deno PDF integration tests
deno task test:workers                                  # Real Cloudflare workerd (<3 MiB Free cap)
node --test tests/node_smoke.test.mjs                   # Native Node.js ESM smoke test
deno publish --dry-run --allow-dirty                    # Verify JSR slow types & <20 MB cap
```
