# `@pdfs/lambda-pdf` Implementation Roadmap (`0.x.x`)

All releases follow pre-1.0 SemVer (`0.x.x`, never `1.0.0`):
- **Patch (`0.x.y`)**: Performance, binary size, memory, benchmark, and bug-fix improvements without breaking changes or new public features.
- **Minor (`0.x.0`)**: New rendering, asset, CSS, typography, packaging, or engine capabilities.

| Release | Type | Issue | Focus | Key Targets |
|---|---|---|---|---|
| **`v0.2.1`** ✅ | Patch | [#1](https://github.com/luisfelipeluis49/lambda-pdf/issues/1) | Size, memory, Node cold start & adaptive PDF compression | **Shipped:** `2.72 MiB` CF upload (`-175 KB`), Node cold `242 ms` (beats Puppeteer `322 ms`), Deno cold `184 ms`, smaller Tier 1–3 PDFs |
| **`v0.3.0`** ✅ | Minor | [#2](https://github.com/luisfelipeluis49/lambda-pdf/issues/2) | Native vector `<svg>` & `data:image/svg+xml` | **Shipped:** Pure-Rust vector SVG renderer (`+28 KB` gzip -> `2.75 MiB` CF upload), full path/arc/shapes/text/transforms/gradients |
| **`v0.4.0`** ✅ | Minor | [#3](https://github.com/luisfelipeluis49/lambda-pdf/issues/3) | WOFF2 (Google Fonts) & WebP images | **Shipped:** Native WOFF2/WOFF1 (`wuff`) + inline `@font-face` data URIs + pure-Rust WebP (`image-webp`) image decoding; `2.912 MiB` CF upload (`< 3.000 MiB` Free cap) |
| **`v0.5.0`** ✅ | Minor | [#4](https://github.com/luisfelipeluis49/lambda-pdf/issues/4) | CSS layout & print pagination parity | **Shipped:** `::before`/`::after` (`content` + `attr()`), table `rowspan`, `position: fixed` per-page repeat, `break-after: avoid`, `radial-gradient()`, `background-size`/`position`/`repeat`; `2.985 MiB` CF upload (`< 3.000 MiB` Free cap) |
| **`v0.6.0`** ✅ | Minor | [#5](https://github.com/luisfelipeluis49/lambda-pdf/issues/5) | HarfBuzz shaping & BiDi RTL | **Shipped:** Pure-Rust HarfBuzz (`rustybuzz`) + UAX #9 BiDi (`unicode-bidi`) + CSS `direction`/`unicode-bidi` + HTML `dir` + Brotli-11 embedded fonts; `2.910 MiB` CF upload (`25 ms` warm Tier 2 p50, zero ASCII regression) |
| **`v0.7.0`** ✅ | Minor | [#6](https://github.com/luisfelipeluis49/lambda-pdf/issues/6) | Companion npm package & `workers-lite` | **Shipped:** `tools/build_npm.ts` (`@pdfs/lambda-pdf` ESM with `./wasm` + `./wasm-lite` + `.d.ts`), `lite-fonts` feature (**`2.506 MiB`** CF upload = **506 KB headroom**, `21 ms` warm p50 in `workerd`), `.github/workflows/publish-npm.yml` |
| **`v0.7.1`** ✅ | Patch | [#7](https://github.com/luisfelipeluis49/lambda-pdf/issues/7) | Real cloud hardware benchmarks | **Shipped:** Deployable AWS Lambda `arm64` SAM (`128/256/512 MB`, CloudWatch `REPORT` parser) + Cloudflare Workers (`wrangler.toml` + `workerd` full/lite local & live edge runners) |
| **`v0.8.0`** ✅ | Minor | [#8](https://github.com/luisfelipeluis49/lambda-pdf/issues/8) | Optional N-API binary & enterprise PDF | **Shipped:** Extended `PDFOptions.metadata` (`title`/`author`/`subject`/`keywords`/`creator`/`pdfa`), Skia `Picture` Form XObject reuse for repeated `<thead>`/`position: fixed`/static headers & footers, `registerNativeRenderer` hook + standalone `native/` cdylib crate (`2.914 MiB` full / `2.510 MiB` lite CF upload) |

## Execution Policy per Release
1. Implement issue scope cleanly with unit & integration tests (Rust + Deno + Node + real Cloudflare `workerd`).
2. Verify all gates: `cargo test --lib -p lambda_pdf_rs`, `deno task build`, `deno task check`, `deno task test`, `deno task test:workers`, `node --test tests/node_smoke.test.mjs`, `deno publish --dry-run --allow-dirty`.
3. Bump version in `deno.json` and `rs_lib/Cargo.toml` (`0.x.y` patch or `0.x.0` minor), tag `v0.x.y`, push to trigger JSR OIDC publishing, close the GitHub issue with measured before/after metrics, and refresh `docs/` benchmarks.
