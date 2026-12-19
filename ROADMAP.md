# `@pdfs/lambda-pdf` Implementation Roadmap (`0.x.x`)

All releases follow pre-1.0 SemVer (`0.x.x`, never `1.0.0`):
- **Patch (`0.x.y`)**: Performance, binary size, memory, benchmark, and bug-fix improvements without breaking changes or new public features.
- **Minor (`0.x.0`)**: New rendering, asset, CSS, typography, packaging, or engine capabilities.

| Release | Type | Issue | Focus | Key Targets |
|---|---|---|---|---|
| **`v0.2.1`** | Patch | [#1](https://github.com/luisfelipeluis49/lambda-pdf/issues/1) | Size, memory, Node cold start & adaptive PDF compression | Remove duplicate `image` crate (`libpng`/`libjpeg` already in Skia) for `< 2.65 MiB` CF Workers gzip; Node direct `.wasm` fast path (`< 260 ms` cold); adaptive zlib compression; 2 MB Wasm stack toward 128 MB Lambda tier |
| **`v0.3.0`** | Minor | [#2](https://github.com/luisfelipeluis49/lambda-pdf/issues/2) | Native vector `<svg>` & `data:image/svg+xml` | Render inline `<svg>` elements and SVG data URIs directly to Skia PDF vectors (`path`, `rect`, `circle`, `ellipse`, `line`, `polyline`, `polygon`, `text`, `g`, transforms, gradients) while staying `< 3.00 MiB` gzipped |
| **`v0.4.0`** | Minor | [#3](https://github.com/luisfelipeluis49/lambda-pdf/issues/3) | WOFF2 (Google Fonts) & WebP images | WOFF2 -> TTF/OTF decoding so Google Fonts `<link>` works out of the box; WebP image decoding |
| **`v0.5.0`** | Minor | [#4](https://github.com/luisfelipeluis49/lambda-pdf/issues/4) | CSS layout & print pagination parity | `::before`/`::after`, table `rowspan`, `position: fixed` per-page repeat, `break-after: avoid`, `radial-gradient()`, `background-size`/`position` |
| **`v0.6.0`** | Minor | [#5](https://github.com/luisfelipeluis49/lambda-pdf/issues/5) | HarfBuzz shaping & BiDi RTL | Route complex/RTL scripts (Arabic, Hebrew, Indic, Thai) + kerning/ligatures through Skia `Paragraph` while keeping the fast ASCII advance table |
| **`v0.7.0`** | Minor | [#6](https://github.com/luisfelipeluis49/lambda-pdf/issues/6) | Companion npm package & `workers-lite` | Native npm `"./wasm"` export (`import wasm from "@pdfs/lambda-pdf/wasm"`) + `< 2.1 MiB` `workers-lite` variant |
| **`v0.7.1`** | Patch | [#7](https://github.com/luisfelipeluis49/lambda-pdf/issues/7) | Real cloud hardware benchmarks | Live AWS Lambda `arm64` (128–512 MB) CloudWatch + deployed Cloudflare Workers edge measurements |
| **`v0.8.0`** | Minor | [#8](https://github.com/luisfelipeluis49/lambda-pdf/issues/8) | Optional N-API binary & enterprise PDF | Optional native Node.js binding + PDF Form XObject reuse for repeated headers/footers & extended metadata |

## Execution Policy per Release
1. Implement issue scope cleanly with unit & integration tests (Rust + Deno + Node + real Cloudflare `workerd`).
2. Verify all gates: `cargo test --lib -p lambda_pdf_rs`, `deno task build`, `deno task check`, `deno task test`, `deno task test:workers`, `node --test tests/node_smoke.test.mjs`, `deno publish --dry-run --allow-dirty`.
3. Bump version in `deno.json` and `rs_lib/Cargo.toml` (`0.x.y` patch or `0.x.0` minor), tag `v0.x.y`, push to trigger JSR OIDC publishing, close the GitHub issue with measured before/after metrics, and refresh `docs/` benchmarks.
