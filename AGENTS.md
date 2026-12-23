# AGENTS.md — `@pdfs/lambda-pdf`

Lean engineering contract for coding agents working in this repository. Only non-obvious architectural invariants, verification commands, and toolchain gotchas live here.

## Architecture & Invariants

- **Engine:** Pure Rust + Google Skia (`skia-safe` 0.91.0, `features = ["textlayout", "pdf", "binary-cache"]` — `"textlayout"` is required for Skia's HarfBuzz PDF font subsetter!) compiled to `wasm32-unknown-emscripten` (`rs_lib/src/main.rs` -> `lambda_pdf_wasm` bin, `opt-level = 3`, `lto = "fat"`, `+simd128,+bulk-memory,+nontrapping-fptoint`, `-O2` + Binaryen `--one-caller-inline-max-function-size=1200`), bundled by `tools/build_wasm.ts` into:
  1. `_wasm/lambda_pdf_wasm.mjs` + `.d.ts` (~3.75 MB deflate-raw+base64 inline ESM fallback for bundled environments; on filesystem runtimes Deno/Node/Bun `src/wasm.ts` loads the 20 KB runtime + adjacent `.wasm` directly, enabling **128 MB AWS Lambda** survival at `~95 MB` PSS).
  2. `_wasm/lambda_pdf_wasm_runtime.mjs` + `.d.ts` (~20 KB runtime glue only, zero inline base64, zero `node:*`, zero `WebAssembly.compile`) + `_wasm/lambda_pdf_wasm.wasm` (~7.36 MiB raw / 2.80 MiB gzipped, raw budget 7.75 MiB) for `workers.ts` (`@pdfs/lambda-pdf/workers`).
  3. `_wasm/lambda_pdf_wasm_lite.wasm` (`deno task build:lite`, `--features lite-fonts`, `opt-level = "z"` + `wasm-opt -Oz`, ~6.51 MiB raw / 2.45 MiB gzipped, raw budget 6.85 MiB) shipped via the companion npm package (`tools/build_npm.ts`, `dist/npm/`).
  Cloudflare Workers has no compressed size limit any more, only 64 MiB uncompressed; what limits a PDF Worker is 10 ms of CPU per request on the Free plan and 128 MB of memory. The raw-size budgets in `tools/build_wasm.ts` protect start-up time and memory.
  No headless browser, no `wasm-bindgen`, no runtime filesystem or network inside Rust/Wasm (`-sNO_FILESYSTEM=1`).
- **Decoupled Wasm & Native Bridge:** `src/wasm_bridge.ts` holds `registerWasmLoader`, `registerNativeRenderer` (optional native addon hook for `native/` with automatic Wasm fallback), and `renderPdfWasm` with zero static import of `_wasm/lambda_pdf_wasm.mjs` so Wrangler/esbuild tree-shakes away the inline base64 bundle when importing `@pdfs/lambda-pdf/workers`. `src/io.ts` uses an indirect `"node:" + "fs/promises"` dynamic import so Workers builds require zero `nodejs_compat`. Engine warnings (`missing_glyph`, `table_overflow`; a new code must be added to `ENGINE_WARNING_CODES`) cross from Rust as JSON through the optional `_lambda_pdf_warnings_ptr`/`_len` exports; older `.wasm` files without them must keep working, and native renderers do not report them.
- **Coordinate System:** Skia PDF uses 72 DPI points; CSS/Puppeteer uses 96 DPI pixels. `render.rs` applies `canvas.scale((0.75, 0.75))` immediately after `document.begin_page(...)` so all HTML/CSS/Taffy layout math stays in CSS px.
- **Embedded Fonts, Shaping & Post-Processing:** HarfBuzz-subsetted Brotli-11 Sans (Open Sans Regular/Bold/Italic/BoldItalic), Serif (Liberation Serif Regular), and Mono (Liberation Mono Regular) are compiled into the Wasm binary via `include_bytes!` in `rs_lib/src/fonts.rs` and lazily decompressed via `brotli-decompressor` — never rely on `/usr/share/fonts`. Custom fonts support TTF, OTF, WOFF2, WOFF1 (`wuff`), variable `fvar`/`wght` axes, and Google Fonts `unicode-range` subset filtering. Plain ASCII LTR runs use the fast `[f32; 95]` advance table; RTL/complex scripts, OpenType features, and combining marks route through `rustybuzz` + `unicode-bidi` with `alloc_run_text_pos` ToUnicode searchability. `rs_lib/src/pdf_post.rs` handles PDF/A-3b ZUGFeRD/Factur-X `/EmbeddedFiles`, PDF/UA-1, ISO 32000-2 AES-256 R=6 encryption, PAdES `/ByteRange`, and true `/Subtype /Form` XObject deduplication.
- **I/O & Security Boundary:** All filesystem (`path`, `addStyleTag({ path })`, `file://`) and network (`goto`, remote stylesheets/images/fonts) I/O stays in TypeScript (`src/io.ts`, `src/assets.ts`) with SSRF/IMDS/private-IP blocking, manual redirect hop validation, streaming byte/count/concurrency limits, `file://` directory confinement, and `onWarning` diagnostics. Rust enforces WOFF2/image/CSS-Grid/FFI bomb caps and safe PDF `/URI` schemes.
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

- **JSR Rewrites Wasm Imports:** Publishing renames the import modules inside `.wasm` files (`env` -> `./env`), which no local build shows. `addJsrImportAliases()` in `tools/build_wasm.ts` offers both names; the `verify-published` job in `publish.yml` checks the real download.
- **Wasm Stack:** Layout recurses once per DOM level (`MAX_DOM_DEPTH = 512` in `html.rs`) and an overflow of `-sSTACK_SIZE` (4 MiB) is not trapped: it silently corrupts memory. Native tests cannot show this, so keep `tests/deep_nesting.test.ts` passing on a real Wasm build. The host's own call stack can still end a very deep render with a `RangeError`, after which `wasm_bridge.ts` replaces the instance.
- **Whitespace:** Use `is_css_space` (`inline.rs`), never `str::trim()` or `is_whitespace()`, to decide whether text collapses: U+00A0 and other Unicode spaces are content.
- **Intrinsic Widths:** Table column measuring caches `PreparedInline` for the real layout pass (`LayoutEngine::prepare_inline`). Anything that changes a width (such as `text-indent`) belongs inside `intrinsic_widths`, or it is counted twice.

- **Inline Padding:** Left/right padding is part of the width of an element's first and last word (`add_inline_padding`), so every pass counts it. Never add it again per painted run. `measure_prepared_inline` and `layout_prepared_inline` must break lines at the same places.
- **Shaping:** Shape through `CachedFont::shape_font()`, which keeps the parsed face and its shape plans. `rustybuzz::shape()` builds a new plan per call, which costs more than shaping a word.
- **Structure Tree:** Skia writes the child elements of a structure element before its own text, so text next to a link or a block needs its own `Span` (`has_tagged_inline`). Attributes such as `/Scope` need a pass over the finished PDF; add them only for PDF/UA.
- **Formatting:** Never run `cargo fmt`. The Rust code is not formatted with rustfmt, and it rewrites every file.

- **Memory:** Wasm memory never shrinks, so the peak of one render counts, and layout is the peak. What lives per word, line or box is multiplied by thousands: share styles through `StyleCache`, keep adjacent words in one `LaidOutRun`, shrink vectors that outlive their function (a `Vec` of large items starts with room for four), and free inputs once they are consumed. `tests/issue_22_memory.test.ts` holds a budget per kind of document.
- **Memory Limit:** `addMemoryLimit()` in `tools/build_wasm.ts` patches the Emscripten glue so that `Module.maxMemoryBytes` caps growth and `Module.memoryDenied` reports a refusal. The bridge treats a refusal as an error even if the render returned 0, and drops the instance.

## Releases

- **Website:** Update the website (`docs/`: pages, version numbers, benchmark data, playground engine, OG cards) only in major and minor releases (`0.8.x` -> `0.9.0`), never in patch releases (`0.8.7` -> `0.8.8`). A patch release changes the code, `README.md`, `ROADMAP.md` and the version files. Collect what the website still has to say in the "Next website update" list of `ROADMAP.md`.
- **Publishing:** A `v*` tag publishes to JSR and npm, both through GitHub OIDC with no stored token. npm trusts the file name `publish-npm.yml`, so do not rename it. npm reviews every version after `npm publish` succeeds and serves it only when that ends; a release is done when both `verify-published` jobs pass.

## Verification Loops (Run Before Finishing)

```sh
cargo test --lib -p lambda_pdf_rs                       # Native Rust unit tests
cargo test --lib -p lambda_pdf_rs --features lite-fonts # Lite-fonts unit tests
cargo check --manifest-path native/Cargo.toml           # Optional native cdylib check
deno task build && deno task build:lite                 # Full + lite .wasm + size/func gates
deno task build:npm && deno task test:npm               # Companion npm package + workerd lite test
deno task check                                         # deno fmt --check, deno lint, deno check
deno task test                                          # Full Deno PDF integration tests
deno task test:workers                                  # Real Cloudflare workerd
node --test tests/node_smoke.test.mjs                   # Native Node.js ESM smoke test
deno task verify:docs                                   # Docs data & SEO metadata (also run by CI)
deno publish --dry-run --allow-dirty                    # Verify JSR slow types & <20 MB cap
```
