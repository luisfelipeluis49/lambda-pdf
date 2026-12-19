# AGENTS.md — `@pdfs/lambda-pdf`

Lean engineering contract for coding agents working in this repository. Only non-obvious architectural invariants, verification commands, and toolchain gotchas live here.

## Architecture & Invariants

- **Engine:** Pure Rust + Google Skia (`skia-safe` 0.91.0) compiled to `wasm32-unknown-emscripten` (`rs_lib/src/main.rs` -> `lambda_pdf_wasm` bin), bundled by `tools/build_wasm.ts` into a single gzip+base64 inline ESM module (`_wasm/lambda_pdf_wasm.mjs` + `.d.ts`). No headless browser, no `wasm-bindgen`, no runtime filesystem or network inside Rust/Wasm (`-sNO_FILESYSTEM=1`).
- **Coordinate System:** Skia PDF uses 72 DPI points; CSS/Puppeteer uses 96 DPI pixels. `render.rs` applies `canvas.scale((0.75, 0.75))` immediately after `document.begin_page(...)` so all HTML/CSS/Taffy layout math stays in CSS px.
- **Embedded Fonts:** Sans (Open Sans Regular/Bold/Italic/BoldItalic), Serif (Liberation Serif Regular/Bold), and Mono (Liberation Mono Regular) are compiled into the Wasm binary via `include_bytes!` in `rs_lib/src/fonts.rs` — never rely on `/usr/share/fonts`.
- **I/O Boundary:** All filesystem (`path`, `addStyleTag({ path })`, `file://`) and network (`goto`, remote stylesheets/images/fonts) I/O stays in TypeScript (`src/io.ts`, `src/assets.ts`). Rust receives a self-contained JSON `RenderRequest`.
- **JSR Limits & Typing:** Published as `@pdfs/lambda-pdf` on JSR. Hard caps: **20 MB** per-file, total, and gzipped (CI enforces an 18 MB ceiling in `tools/build_wasm.ts`). Public TypeScript API (`mod.ts`, `src/types.ts`) must pass JSR's **no slow types** check with explicit types on all exports.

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
cargo test --lib -p lambda_pdf_rs    # Native Rust HTML/CSS/pagination unit tests
deno task build                      # Build & gzip-inline Wasm (~4.2 MB ESM) + size gate
deno task check                      # deno fmt --check, deno lint, deno check mod.ts
deno task test                       # Full Deno PDF integration tests (uses pdfinfo/pdftotext)
node --test tests/node_smoke.test.mjs # Native Node.js ESM smoke test
deno publish --dry-run --allow-dirty # Verify JSR slow types, file manifest, and <20 MB cap
```
