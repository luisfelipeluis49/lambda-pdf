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
| **`v0.8.1`** ✅ | Patch | — | 128 MB Lambda pass & outline fix | **Shipped:** Filesystem `.wasm` direct loader (`-95%` import, `-73 ms` Node cold start), `8 MiB` initial Wasm memory + Skia cache caps -> **passes 128 MB AWS Lambda at `94.6 MB` PSS**, real nested `H1`–`H6` outline titles (`Outline::StructureElementHeaders`), zero-scroll docs overhaul |
| **`v0.8.2`** ✅ | Patch | [#9](https://github.com/luisfelipeluis49/lambda-pdf/issues/9) | Security, DoS bombs, bundler & CI gates | **Shipped:** SSRF/IMDS + `file://` jail + `AssetSecurityOptions`, WOFF2/WebP/Grid-`repeat()`/FFI/URI bomb guards, `"sideEffects"` tree-shaking fix + `esbuild` test, full CI gates (`test:workers`, `build:lite`, `test:npm`, `native`) |
| **`v0.8.3`** ✅ | Patch | [#10](https://github.com/luisfelipeluis49/lambda-pdf/issues/10) | Tailwind CSS v3/v4 & modern CSS | **Shipped:** Escaped Tailwind selectors, `@layer` (Cascade L5), `@property`, CSS nesting, `oklch()`/`oklab()`/`hwb()`/`color-mix()`, `:is()`/`:where()`/`:not()`/`:has()`, `@media (width >= ...)`, `calc()` with `%`, `min()`/`max()`/`clamp()`, logical props, `%` `border-radius`/`translate`/`padding`, `<html>` `rem` scaling (`2.942 MiB` CF upload) |
| **`v0.8.4`** ✅ | Patch | [#11](https://github.com/luisfelipeluis49/lambda-pdf/issues/11) | Google Fonts, variable fonts & CJK | **Shipped:** `@font-face` `unicode-range` + HTML subset pre-filtering, multi-font fallback itemization, variable fonts (`fvar`/`wght`), searchable `alloc_run_text_pos` ToUnicode, CJK kinsoku line breaking, `&shy;`, `tabular-nums`, `<bdi>` BiDi isolation (`2.958 MiB` CF upload, `25 ms` warm p50) |
| **`v0.8.5`** ✅ | Patch | [#12](https://github.com/luisfelipeluis49/lambda-pdf/issues/12) | Layout, tables, forms, SVG & photo DPI | **Shipped:** `position: static` containing-block fix, inline `<img>`/`<svg>`, `grid-column: 1/-1` + `auto-fit`/`aspect-ratio`, `border-collapse` + `<colgroup>`/`<caption>`/repeatable `<tfoot>`, `@page :first`, form controls, SVG `<use>`/`<clipPath>`/`<marker>`/`<style>`/`<image>`, `imageQuality` + `maxImageDpi` + WebP EXIF (`2.994 MiB` CF upload) |
| **`v0.8.6`** ✅ | Patch | [#13](https://github.com/luisfelipeluis49/lambda-pdf/issues/13) | Enterprise PDF compliance & XObjects | **Shipped:** Pure-Rust `pdf_post.rs` (PDF/A-3b ZUGFeRD/Factur-X `/EmbeddedFiles`+`/AF`, PDF/UA-1, ISO 32000-2 AES-256 R=6 encryption verified w/ Poppler, PAdES `/ByteRange` `sign` hook, true `/Subtype /Form` XObjects, CSS `@page` margin boxes) + subsetted embedded fonts -> **`2.780 MiB`** full CF upload (`24 ms` warm p50, `3.71 MB` inline ESM) |
| **`v0.8.7`** ✅ | Patch | [#14](https://github.com/luisfelipeluis49/lambda-pdf/issues/14) | Puppeteer DX, `<2.45 MiB` lite & `native/` | **Shipped:** `setExtraHTTPHeaders`/`setCookie`/`setUserAgent`/`setJavaScriptEnabled`/`setDefaultNavigationTimeout`/`browser.isConnected`/`onWarning`, updated `SKILL.md` & npm `.d.ts`, O(N log N) `paginate.rs` + O(N) `html.rs` + 96-DPI blur + cached `FontRegistry`/`rustybuzz::Face` (**`20 ms`** full / **`17 ms`** lite warm p50 in `workerd`, **`2.788 MiB`** full / **`2.442 MiB`** lite CF upload = **571 KB headroom**), `native/` release profile & ESM loader |
| **`v0.8.8`** ✅ | Patch | [#15](https://github.com/luisfelipeluis49/lambda-pdf/issues/15)–[#20](https://github.com/luisfelipeluis49/lambda-pdf/issues/20) | JSR loading on Node/Workers & rendering fixes | **Shipped:** loader accepts the `.wasm` import names JSR rewrites + post-publish check, upright repeated `<thead>`/`position: fixed`/static header & footer, `text-indent`, `&nbsp;`-only paragraphs, content minimums for auto table columns, `missing_glyph` warning + no `.notdef` in PDF/A, 4 MiB Wasm stack (`2.815 MiB` full / `2.459 MiB` lite CF upload) |

## Execution Policy per Release
1. Implement issue scope cleanly with unit & integration tests (Rust + Deno + Node + real Cloudflare `workerd`).
2. Verify all gates: `cargo test --lib -p lambda_pdf_rs`, `deno task build`, `deno task check`, `deno task test`, `deno task test:workers`, `node --test tests/node_smoke.test.mjs`, `deno publish --dry-run --allow-dirty`.
3. Bump version in `deno.json` and `rs_lib/Cargo.toml` (`0.x.y` patch or `0.x.0` minor), tag `v0.x.y`, push to trigger JSR OIDC publishing, and close the GitHub issue with measured before/after metrics.
4. Major and minor releases only: update the website (`docs/`: pages, benchmark data, playground engine, OG cards) with everything in the list below. Patch releases leave `docs/` as it is.

## Next website update

- Remove the 3 MiB compressed upload cap and its "headroom" (`docs.html`, `index.html`, `benchmarks.html`, `llms*.txt`, `app.js`, OG cards, and `freePlanCapMiB`/`paidPlanCapMiB`/`fitsFreePlan` in the benchmark JSON). Cloudflare counts only the uncompressed size, up to 64 MiB on every plan. Name the 10 ms CPU limit of the Free plan instead ([#21](https://github.com/luisfelipeluis49/lambda-pdf/issues/21)).
- Document `maxMemoryBytes`, `PDFMemoryLimitError` and the document sizes that fit in 128 MB ([#22](https://github.com/luisfelipeluis49/lambda-pdf/issues/22)).
- Document the `table_overflow` warning.
- Playground engine, version numbers and benchmark figures are from 0.8.7.

## Visible changes for the 0.9.0 release notes

- Tables without a width are as wide as their content, as in browsers. Add `width: 100%` to fill the page.
- `margin`, `padding`, `width` and `max-width` of `<body>` take effect. The default body margin stays 0.
- Default heading sizes and margins follow the font size (`em`), and nested lists have no extra margins.
- `cellpadding` and `<table border>` apply to cells; `<li value>`, `<ol reversed>` and list `type` work.
- Images keep their proportions with `display: block`, `max-height` and `min-height`.
- Padding of inline elements takes up room also without a background.
- PDF/UA output has no clickable links in page headers, footers and other artifacts.
