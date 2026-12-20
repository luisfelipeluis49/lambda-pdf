# `lambda_pdf_native` — Optional Native Renderer Addon / C ABI Bridge

This standalone Rust crate compiles `@pdfs/lambda-pdf`'s Rust + Skia engine directly into an optimized native shared library (`cdylib`, with `[profile.release]` `opt-level = 3`, `lto = "fat"`, `codegen-units = 1`, `panic = "abort"`, `strip = true`) with zero WebAssembly boundary overhead and native CPU SIMD acceleration.

It is intentionally **excluded** from the root Cargo workspace and JSR package so default serverless/edge builds (Cloudflare Workers, AWS Lambda, Deno, Node.js Wasm) remain completely zero-bloat.

## Building

```sh
cargo build --release --manifest-path native/Cargo.toml
```

Verify unit & C ABI tests:

```sh
RUSTFLAGS="-D warnings" cargo test --manifest-path native/Cargo.toml
```

Release artifacts are emitted to `native/target/release/`:
- Linux: `liblambda_pdf_native.so`
- macOS: `liblambda_pdf_native.dylib`
- Windows: `lambda_pdf_native.dll`

## Exported C ABI & N-API Wrapper

- **Rust / N-API wrapper:** `lambda_pdf_native::render_pdf_native(request_json: &str) -> Result<Vec<u8>, String>`
- **C ABI:**
  - `LambdaPdfNativeResult lambda_pdf_native_render(const uint8_t *req_ptr, size_t req_len)`
  - `void lambda_pdf_native_free(LambdaPdfNativeResult result)`

## Wiring into `@pdfs/lambda-pdf`

### Option 1: Using `native/index.mjs` (Automatic Discovery + Wasm Fallback)

`native/index.mjs` probes for `@pdfs/lambda-pdf-native-${platform}-${arch}`, `@pdfs/lambda-pdf-native`, or an explicit `.node`/ESM addon path via `node:module` `createRequire` / dynamic `import()`, and silently leaves the WebAssembly engine active if unavailable:

```ts
import { pdf, registerNativeRenderer } from "@pdfs/lambda-pdf";
import { tryRegisterNativeRenderer } from "./native/index.mjs";

const usingNative = await tryRegisterNativeRenderer(registerNativeRenderer);
console.log(usingNative ? "Using native Skia addon" : "Using WebAssembly engine");

const bytes = await pdf("<h1>Rendered with Skia!</h1>");
```

You can also point directly to a local N-API binary:

```ts
await tryRegisterNativeRenderer(registerNativeRenderer, {
  addonPath: "./path/to/lambda_pdf_native.node",
});
```

### Option 2: Manual `registerNativeRenderer` Registration

Register any custom N-API, `koffi`, `Deno.dlopen`, or `bun:ffi` binding directly. If the native renderer throws a load/init error, `@pdfs/lambda-pdf` automatically falls back to the built-in WebAssembly engine:

```ts
import { pdf, registerNativeRenderer } from "@pdfs/lambda-pdf";

registerNativeRenderer((requestJson: string): Uint8Array => {
  // Call your N-API binding or FFI wrapper around `lambda_pdf_native_render`
  // and return the resulting PDF bytes as a Uint8Array.
  return myNativeAddon.renderPdfFromJson(requestJson);
});

const bytes = await pdf("<h1>Rendered natively with Skia!</h1>");

// Unregister to revert to the WebAssembly engine:
registerNativeRenderer(null);
```
