# `lambda_pdf_native` — Optional Native Renderer Addon / C ABI Bridge

This standalone Rust crate compiles `@pdfs/lambda-pdf`'s Rust + Skia engine directly into a native shared library (`cdylib`) with zero WebAssembly boundary overhead and native CPU SIMD acceleration.

It is intentionally **excluded** from the root Cargo workspace and JSR package so default serverless/edge builds (Cloudflare Workers, AWS Lambda, Deno, Node.js Wasm) remain completely zero-bloat.

## Building

```sh
cargo build --release --manifest-path native/Cargo.toml
```

Artifacts are emitted to `native/target/release/`:
- Linux: `liblambda_pdf_native.so`
- macOS: `liblambda_pdf_native.dylib`
- Windows: `lambda_pdf_native.dll`

## Exported C ABI & N-API Wrapper

- **Rust / N-API wrapper:** `lambda_pdf_native::render_pdf_native(request_json: &str) -> Result<Vec<u8>, String>`
- **C ABI:**
  - `LambdaPdfNativeResult lambda_pdf_native_render(const uint8_t *req_ptr, size_t req_len)`
  - `void lambda_pdf_native_free(LambdaPdfNativeResult result)`

## Wiring into `@pdfs/lambda-pdf`

Register your native N-API or FFI binding with `registerNativeRenderer` from `@pdfs/lambda-pdf`. If the native addon fails to load or initialize on a platform, `@pdfs/lambda-pdf` automatically falls back to the built-in WebAssembly engine.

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
