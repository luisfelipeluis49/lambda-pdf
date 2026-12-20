# `@pdfs/lambda-pdf`

Lightweight, Puppeteer-compatible HTML/CSS-to-PDF engine powered by **Rust + Google Skia** compiled to WebAssembly — built for **AWS Lambda**, **Cloudflare Workers**, **Deno**, **Node.js 18+**, and **Bun** without headless Chromium or system fonts.

> **Live Benchmarks, Cost Calculator (USD/EUR/BRL) & Docs:** [`https://luis-silva.me/lambda-pdf/`](https://luis-silva.me/lambda-pdf/) · **JSR Package:** [`@pdfs/lambda-pdf`](https://jsr.io/@pdfs/lambda-pdf)

- **~3.89 MB single-file ESM** for AWS Lambda / Deno / Node / Bun, PLUS a dedicated **`@pdfs/lambda-pdf/workers`** entrypoint (**2.91 MiB total gzipped** full, or **2.51 MiB** with `wasm-lite` = **502 KB headroom** under Cloudflare Workers' 3 MiB Free Plan cap with zero `nodejs_compat` required!)
- **Zero system font dependencies** — embeds Brotli-compressed Open Sans (Regular/Bold/Italic/BoldItalic), Liberation Serif (Regular), and Liberation Mono (Regular), plus custom `@font-face` (**WOFF2, WOFF1, TTF, OTF**, remote URLs & inline `data:` URIs) and `page.addFont()` support
- **Drop-in Puppeteer PDF API** — exports `launch()`, `Browser`, `Page`, `pdf()`, `createPDFStream()`, all 18 Puppeteer `PDFOptions` properties plus optional `metadata` (`author`, `subject`, `keywords`, `creator`, `pdfa`) and `registerNativeRenderer()` hook
- **Real Skia PDF vector output** — selectable/subsetted text with **pure-Rust HarfBuzz shaping & UAX #9 BiDi RTL** (Arabic, Hebrew, Devanagari/Indic, Thai, combining marks, kerning, ligatures), **native vector `<svg>` & `data:image/svg+xml`**, **WebP/PNG/JPEG/GIF images**, Flexbox & CSS Grid (`taffy`), `::before`/`::after`, table `rowspan` + repeating `<thead>` (`Picture` Form XObject reuse), `position: fixed` per-page repetition, `break-after: avoid`, `linear-gradient()` & `radial-gradient()`, `background-size`/`position`/`repeat`, headers/footers (`.pageNumber`, `.totalPages`, `.title`, `.date`, `.url`), clickable links, Tagged PDF (`tagged`), and PDF outlines (`outline`)

## Installation

```sh
# Deno
deno add jsr:@pdfs/lambda-pdf

# Node.js / npm / AWS Lambda
npx jsr add @pdfs/lambda-pdf

# pnpm / bun
pnpm dlx jsr add @pdfs/lambda-pdf
bunx jsr add @pdfs/lambda-pdf
```

## Quick Start

### 1. Functional Serverless API (Recommended for AWS Lambda)

```ts
import { pdf } from "@pdfs/lambda-pdf";

export const handler = async () => {
  const bytes = await pdf(
    `<!doctype html>
    <html>
      <head>
        <title>Invoice #1042</title>
        <style>
          body { font-family: sans-serif; color: #0f172a; }
          .card { background: #f8fafc; border: 1px solid #cbd5e1; border-radius: 8px; padding: 16px; }
        </style>
      </head>
      <body>
        <div class="card">
          <h1>Invoice #1042</h1>
          <p>Generated on AWS Lambda without Chromium.</p>
        </div>
      </body>
    </html>`,
    {
      format: "A4",
      printBackground: true,
      margin: { top: "20mm", right: "15mm", bottom: "20mm", left: "15mm" },
      displayHeaderFooter: true,
      footerTemplate:
        `<div style="font-size:9px;width:100%;text-align:center;color:#64748b;">
          Page <span class="pageNumber"></span> of <span class="totalPages"></span>
        </div>`,
    },
  );

  return {
    statusCode: 200,
    headers: { "content-type": "application/pdf" },
    isBase64Encoded: true,
    body: Buffer.from(bytes).toString("base64"),
  };
};
```

### 2. Drop-In Puppeteer API

```ts
import puppeteer from "@pdfs/lambda-pdf";

const browser = await puppeteer.launch();
const page = await browser.newPage();
await page.setContent("<h1>Hello from lambda-pdf</h1>", {
  waitUntil: "networkidle0",
});
await page.addStyleTag({ content: "h1 { color: #1d4ed8; }" });
await page.emulateMediaType("screen");

const pdfBytes = await page.pdf({
  format: "Letter",
  printBackground: true,
  path: "output.pdf",
});

// Or stream directly:
const stream = await page.createPDFStream({ format: "A4" });

await browser.close();
```

### 3. Cloudflare Workers (`@pdfs/lambda-pdf/workers`)

Cloudflare Workers disallows dynamic `WebAssembly.compile(bytes)` at runtime. Use the lightweight `@pdfs/lambda-pdf/workers` entrypoint (only **11.4 KB gzipped JS** + **2.90 MiB gzipped `.wasm`** = **2.91 MiB total**, or **2.51 MiB total** with the `wasm-lite` variant from `deno task build:npm`, fitting the **3 MiB Free Plan** cap with **zero `nodejs_compat` flag required**):

```ts
import wasm from "../node_modules/@pdfs/lambda-pdf/_wasm/lambda_pdf_wasm.wasm";
import { init, pdf } from "@pdfs/lambda-pdf/workers";

// Top-level safe: registers the pre-compiled module lazily (0 ms startup).
init(wasm);

export default {
  async fetch(_request: Request): Promise<Response> {
    const bytes = await pdf(
      "<h1>Hello from Cloudflare Workers!</h1><p>Zero Chromium, zero nodejs_compat.</p>",
      { format: "A4", printBackground: true },
    );
    return new Response(bytes, {
      headers: { "content-type": "application/pdf" },
    });
  },
};
```

> **Tip:** `wrangler` automatically bundles `.wasm` imports as `CompiledWasm` (`WebAssembly.Module`). For maximum Free Plan headroom (**2.51 MiB** total = **502 KB** left for your Worker code), build the companion npm package (`deno task build:npm`) and import `@pdfs/lambda-pdf/wasm-lite` (Open Sans Regular/Bold embedded; add custom WOFF2/TTF fonts on demand).

### 4. Extended PDF Metadata, PDF/A & Optional Native Bridge

```ts
import { pdf, registerNativeRenderer } from "@pdfs/lambda-pdf";

// Embed PDF Info metadata & enable PDF/A-2b XMP output:
const archivePdf = await pdf(html, {
  format: "A4",
  printBackground: true,
  metadata: {
    title: "Q4 Financial Statement",
    author: "Acme Corp",
    subject: "Quarterly Report",
    keywords: "finance, invoice, pdfa",
    creator: "Acme Billing Engine",
    pdfa: true,
  },
});

// Optional: plug in a native cdylib build from `native/` on dedicated Node/Deno servers
// (automatically falls back to Wasm if unavailable or reset with `null`):
registerNativeRenderer(null);
```

## One-Prompt Migration Skill (Puppeteer → `@pdfs/lambda-pdf`)

This repository ships an Agent Skill at [`skills/migrate-puppeteer-to-lambda-pdf/SKILL.md`](./skills/migrate-puppeteer-to-lambda-pdf/SKILL.md) that migrates any repository's Puppeteer PDF generation to `@pdfs/lambda-pdf` safely (auditing `page.evaluate()`, swapping dependencies, updating code, and verifying generated PDFs).

Copy or link [`skills/migrate-puppeteer-to-lambda-pdf/SKILL.md`](./skills/migrate-puppeteer-to-lambda-pdf/SKILL.md) into your project's skills directory (e.g. `.claude/skills/migrate-puppeteer-to-lambda-pdf/SKILL.md`), then run one prompt:

> *"Use the `migrate-puppeteer-to-lambda-pdf` skill to migrate this repo's PDF generation from Puppeteer to `@pdfs/lambda-pdf`."*

## Puppeteer `PDFOptions` Parity Matrix

| Option | Default | Behavior |
|---|---|---|
| `format` | `'letter'` | Case-insensitive `PaperFormat`: `Letter`, `Legal`, `Tabloid`, `Ledger`, `A0`–`A6` (priority over `width`/`height`) |
| `width` / `height` | Letter | Number (`px`) or CSS unit string (`px`, `in`, `cm`, `mm`, `pt`, `pc`) |
| `landscape` | `false` | Swaps resolved paper width and height |
| `scale` | `1` | Content scale in `[0.1, 2.0]` (`RangeError` outside bounds) |
| `margin` | `0` | `{ top, right, bottom, left }` with CSS units or numbers (`px`) |
| `printBackground` | `false` | Suppresses element backgrounds/gradients unless `true` or `print-color-adjust: exact` |
| `omitBackground` | `false` | Hides default white page canvas for transparent PDFs |
| `pageRanges` | `''` | Comma-separated ranges (`"1-3, 5, 7-"`, `"-2"`) preserving total page count |
| `preferCSSPageSize` | `false` | Applies CSS `@page { size; margin; }` over `format`/`width`/`height`/`margin` |
| `displayHeaderFooter` | `false` | Renders header & footer templates in top/bottom margin bands |
| `headerTemplate` / `footerTemplate` | Chromium defaults | HTML/CSS templates injecting `.date`, `.title`, `.url`, `.pageNumber`, `.totalPages` |
| `path` | `undefined` | Writes output PDF directly to disk (Deno, Node.js, Bun) |
| `tagged` | `true` | Emits PDF accessibility structure tree (`SkPDF::StructureElementNode`) |
| `outline` | `false` | Generates PDF bookmarks/outline from document headings (`<h1>`–`<h6>`) |
| `timeout` | `30_000` | Timeout in ms (`0` disables timeout; configurable via `page.setDefaultTimeout`) |
| `waitForFonts` | `true` | Awaits external `@font-face` fetches (WOFF2, WOFF1, TTF, OTF, inline `data:` URIs) before rendering |
| `metadata` *(extension)* | `undefined` | Optional `{ title, author, subject, keywords, creator, pdfa }` PDF Info & PDF/A-2b metadata |

### Supported `Page`, `Browser` & Engine APIs

- `launch(options?)`, `Browser`: `newPage()`, `pages()`, `close()`, `connected`, `[Symbol.asyncDispose]()`
- `Page`: `setContent()`, `goto()` (`about:blank`, `data:`, `file://`, `http(s)://`), `addStyleTag()`, `addFont()` (TTF/OTF/WOFF2/WOFF1), `emulateMediaType()`, `emulateMediaFeatures()`, `setViewport()`, `viewport()`, `setDefaultTimeout()`, `getDefaultTimeout()`, `pdf()`, `createPDFStream()`, `content()`, `title()`, `url()`, `close()`, `isClosed()`, `[Symbol.asyncDispose]()`
- Workers (`@pdfs/lambda-pdf/workers`): `init(wasmModule)`, `pdf()`, `createPDFStream()`, `launch()` — zero inline base64 Wasm, zero `nodejs_compat`
- Optional Native Hook (`@pdfs/lambda-pdf`): `registerNativeRenderer()`, `hasNativeRenderer()` + standalone [`native/`](./native/README.md) Rust cdylib crate

### HTML, CSS, Vector & Typography Coverage

- **Layout & Pagination:** Flexbox & CSS Grid (`taffy`), HTML tables with `colspan` + `rowspan` + repeating `<thead>` (Skia `Picture` Form XObject reuse), `::before`/`::after` (`content` strings & `attr()`), `position: fixed` per-page repetition, `break-before`/`break-after: avoid`/`break-inside: avoid`, `@page` rules, `@media print` vs `screen`
- **Graphics & Media:** Native vector inline `<svg>` & `data:image/svg+xml` (paths, elliptical arcs, shapes, `<text>`, transforms, gradients), **WebP**, PNG, JPEG, GIF images, `linear-gradient()` & `radial-gradient()`, `background-size`/`background-position`/`background-repeat`, `box-shadow`, `border-radius`, `transform`
- **Typography & Global Scripts:** Pure-Rust HarfBuzz (`rustybuzz`) + UAX #9 BiDi (`unicode-bidi`) for Arabic, Hebrew, Devanagari/Indic, Thai, combining marks, kerning & ligatures (`direction`, `unicode-bidi`, HTML `dir`, `<bdo>`/`<bdi>`), while keeping plain ASCII LTR on a zero-overhead `[f32; 95]` fast path; native WOFF2/WOFF1/TTF/OTF `@font-face` support

### Scope & Limitations

`@pdfs/lambda-pdf` renders HTML & CSS directly with Skia and **does not execute client-side JavaScript**. For dynamic SPAs (React/Vue/Svelte), pre-render HTML server-side (e.g. `renderToStaticMarkup`) and pass the HTML string to `pdf()` or `page.setContent()`.

## Cloud Hardware Benchmark Harnesses

Reproducible local and deployable benchmarks live in [`benchmarks/`](./benchmarks/):

- **Multi-engine benchmark suite (`deno task bench`):** Compares `@pdfs/lambda-pdf` against real **Puppeteer**, **Playwright**, and **Cloudflare `workerd`** across 6 complexity tiers, cold starts, warm latency, memory tiers, visual SSIM, and USD/EUR/BRL economics.
- **AWS Lambda `arm64` SAM harness ([`benchmarks/cloud/aws-lambda/`](./benchmarks/cloud/aws-lambda/README.md)):** Deployable 128/256/512 MB `arm64` functions in your selected AWS Region with CloudWatch `REPORT` log parsing (`--local` Node.js mode included).
- **Cloudflare Workers edge harness ([`benchmarks/cloud/cloudflare-workers/`](./benchmarks/cloud/cloudflare-workers/README.md)):** Ready-to-deploy `wrangler.toml` (zero `nodejs_compat`) + local `workerd` full/lite & live edge runner.

## Building & Testing Locally

### Prerequisites

- Rust stable with `wasm32-unknown-emscripten` (`rustup target add wasm32-unknown-emscripten`)
- Emscripten SDK `4.0.10` (`emsdk install 4.0.10 && emsdk activate 4.0.10` — note `tools/build_wasm.ts` auto-discovers `$EMSDK`, `~/.cache/emsdk`, and `~/emsdk`)
- Deno 2.x and Node.js 18+
- `poppler-utils` (`pdfinfo`, `pdftotext`) for integration test inspection

### Commands

```sh
cargo test --lib -p lambda_pdf_rs                       # Native Rust unit tests
cargo test --lib -p lambda_pdf_rs --features lite-fonts # Lite-fonts unit tests
cargo check --manifest-path native/Cargo.toml           # Optional native cdylib check
deno task build && deno task build:lite                 # Full + lite .wasm + size/func gates
deno task build:npm && deno task test:npm               # Companion npm package + workerd lite test
deno task check                                         # Format, lint, and type-check
deno task test                                          # Full Deno PDF integration suite
deno task test:workers                                  # Real Cloudflare workerd (<3 MiB Free cap)
node --test tests/node_smoke.test.mjs                   # Native Node.js ESM smoke test
deno task bench                                         # Full multi-engine benchmark suite
deno publish --dry-run --allow-dirty                    # Verify JSR package & slow-types
```

## CI, JSR & npm Publishing

This repository includes GitHub Actions workflows in `.github/workflows/ci.yml`, `.github/workflows/publish.yml` (OIDC trusted publishing to [`https://jsr.io/@pdfs/lambda-pdf`](https://jsr.io/@pdfs/lambda-pdf)), `.github/workflows/publish-npm.yml` (companion npm package with native `./wasm` & `./wasm-lite` exports), and `.github/workflows/pages.yml` (GitHub Pages deployment). Every push/tag builds the Wasm bundle, enforces the `< 18 MB` JSR ceiling, `<= 120 KB` max Wasm function guard, and `< 3.000 MiB` Cloudflare Workers Free Plan upload cap, and runs Rust, Deno, `workerd`, and Node.js tests.

## License

MIT — see [`LICENSE`](./LICENSE). Embedded font licenses are documented in [`assets/fonts/LICENSES.txt`](./assets/fonts/LICENSES.txt).
