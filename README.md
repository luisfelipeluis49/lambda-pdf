# `@pdfs/lambda-pdf`

[![npm version](https://img.shields.io/npm/v/@pdfs/lambda-pdf)](https://www.npmjs.com/package/@pdfs/lambda-pdf)
[![JSR version](https://jsr.io/badges/@pdfs/lambda-pdf)](https://jsr.io/@pdfs/lambda-pdf)

Lightweight, Puppeteer-compatible HTML/CSS-to-PDF engine powered by **Rust + Google Skia** compiled to WebAssembly — built for **AWS Lambda**, **Cloudflare Workers**, **Deno**, **Node.js 18+**, and **Bun** without headless Chromium or system fonts.

> **Live Benchmarks, Cost Calculator (USD/EUR/BRL) & Docs:** [`https://luis-silva.me/lambda-pdf/`](https://luis-silva.me/lambda-pdf/) · **JSR Package:** [`@pdfs/lambda-pdf`](https://jsr.io/@pdfs/lambda-pdf)

- **~3.72 MB single-file ESM** for AWS Lambda / Deno / Node / Bun (runs on **128 MB AWS Lambda** at `~95 MB` PSS!), PLUS a dedicated **`@pdfs/lambda-pdf/workers`** entrypoint for Cloudflare Workers (static `.wasm` import, zero `nodejs_compat` required)
- **Zero system font dependencies** — embeds HarfBuzz-subsetted Brotli-11 Open Sans (Regular/Bold/Italic/BoldItalic), Liberation Serif (Regular), and Liberation Mono (Regular), plus custom `@font-face` (**WOFF2, WOFF1, TTF, OTF**, Google Fonts `unicode-range` subset filtering, **variable fonts `fvar`/`wght`**, multi-font fallback itemization) and `page.addFont()` support
- **Drop-in Puppeteer PDF API** — exports `launch()`, `Browser`, `Page`, `pdf()`, `createPDFStream()`, all 18 Puppeteer `PDFOptions` properties, `setExtraHTTPHeaders()`, `setCookie()`, `setUserAgent()`, `setJavaScriptEnabled()`, plus enterprise extensions: **`metadata` (`pdfa: "2b" | "3b"`, `pdfua: true`)**, **`attachments`** (ZUGFeRD / Factur-X XML), **`encryption`** (ISO 32000-2 AES-256 R=6), **`sign`** (PAdES `/ByteRange` hook), **`imageQuality` / `maxImageDpi`**, **`security`** (SSRF/IMDS protection), **`onWarning`**, and `registerNativeRenderer()`
- **Real Skia PDF vector output** — searchable/subsetted text (`alloc_run_text_pos` ToUnicode) with **pure-Rust HarfBuzz shaping & UAX #9 BiDi RTL** (Arabic, Hebrew, Devanagari/Indic, Thai, CJK kinsoku line breaking, `tabular-nums`, combining marks, kerning, ligatures), **Tailwind CSS v3/v4** (`\`-escaped selectors, `@layer`, `@property`, nesting, `oklch()`/`color-mix()`, `:is()`/`:where()`/`:has()`, `calc()` with `%`, logical properties), **native vector `<svg>`** (`<use>`/`<clipPath>`/`<marker>`/`<style>`/`<image>`), **WebP/PNG/JPEG/GIF**, Flexbox & CSS Grid (`taffy`), `::before`/`::after`, table `rowspan` + `<colgroup>` + `border-collapse` + repeating `<thead>`/`<tfoot>`, form controls (`<input>`/`<select>`/`<progress>`/`<details>`), `position: fixed`, CSS `@page` margin boxes (`@top-left`..`@bottom-right`, `counter(page)`), true `/Subtype /Form` XObject deduplication, Tagged PDF/UA-1, and nested `H1`–`H6` outlines

## Installation

```sh
# Deno
deno add jsr:@pdfs/lambda-pdf

# Node.js / AWS Lambda / Cloudflare Workers
npm install @pdfs/lambda-pdf
pnpm add @pdfs/lambda-pdf
bun add @pdfs/lambda-pdf

# The same version from JSR
npx jsr add @pdfs/lambda-pdf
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

Cloudflare Workers disallows dynamic `WebAssembly.compile(bytes)` at runtime. Use the lightweight `@pdfs/lambda-pdf/workers` entrypoint, which needs no `nodejs_compat` flag:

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

`wrangler` bundles `.wasm` imports as `CompiledWasm` (`WebAssembly.Module`) by itself.

**Use the Workers Paid plan in production.** What limits a PDF Worker is CPU time, not size:

| [Workers limit](https://developers.cloudflare.com/workers/platform/limits/) | Free | Paid | This package |
|---|---|---|---|
| CPU time per request | 10 ms | 30 s (up to 5 min) | ~9 ms for a label, ~20 ms for a styled invoice, ~40–105 ms for reports, when warm |
| Memory per isolate | 128 MB | 128 MB | See [Memory](#memory) |
| Worker size, uncompressed | 64 MiB | 64 MiB | ~7.4 MiB |

Cloudflare lets a Worker go over its CPU limit only now and then. On the Free plan, anything larger than a label will at some point answer with error 1102, "Worker exceeded resource limits".

The npm package also has a smaller engine, `@pdfs/lambda-pdf/wasm-lite`. It embeds only Open Sans Regular and Bold and is ~0.85 MiB smaller, so it starts about 10% faster. Warm renders take the same time. Choose it if you bring your own fonts.

### 4. Enterprise Compliance (PDF/A-3b ZUGFeRD/Factur-X, PDF/UA-1, AES-256, PAdES) & Native Bridge

```ts
import { pdf, registerNativeRenderer } from "@pdfs/lambda-pdf";

// Single-call PDF/A-3b + Factur-X / ZUGFeRD XML e-invoice + PDF/UA-1 accessibility:
const einvoicePdf = await pdf(html, {
  format: "A4",
  printBackground: true,
  imageQuality: 85,
  maxImageDpi: 150,
  metadata: {
    title: "Invoice #1042",
    author: "Acme GmbH",
    subject: "EN 16931 E-Invoice",
    keywords: "invoice, factur-x, zugferd, pdfa",
    creator: "Acme Billing Engine",
    pdfa: "3b",
    pdfua: true,
  },
  attachments: [
    {
      name: "factur-x.xml",
      data: xmlString,
      mimeType: "text/xml",
      relationship: "Alternative",
      description: "Factur-X / ZUGFeRD EN 16931 XML",
    },
  ],
  onWarning: (w) => console.warn(`[${w.code}] ${w.message}`),
});

// Or AES-256 R=6 encrypted PDF (mutually exclusive with pdfa) + PAdES external signing:
const confidentialPdf = await pdf(html, {
  format: "A4",
  encryption: {
    userPassword: "open-secret",
    ownerPassword: "admin-secret",
    permissions: { printing: "highResolution", copying: false },
  },
  // sign: async (digestSha256) => await kmsSignCms(digestSha256),
});

// Optional: plug in a native cdylib build from `native/` on dedicated Node/Deno servers
// (see native/index.mjs — automatically falls back to Wasm if unavailable):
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
| `outline` | `false` | Generates nested PDF bookmarks/outline from document headings (`<h1>`–`<h6>`) with real heading text |
| `timeout` | `30_000` | Timeout in ms (`0` disables timeout; configurable via `page.setDefaultTimeout`) |
| `waitForFonts` | `true` | Awaits external `@font-face` fetches (WOFF2, WOFF1, TTF, OTF, `unicode-range` subset filtered) before rendering |
| `metadata` *(extension)* | `undefined` | Optional `{ title, author, subject, keywords, creator, pdfa?: boolean \| "2b" \| "3b", pdfua?: boolean }` |
| `attachments` *(extension)* | `undefined` | Embedded `/EmbeddedFiles` & `/AF` attachments (e.g. ZUGFeRD / Factur-X `factur-x.xml`) |
| `encryption` *(extension)* | `undefined` | ISO 32000-2 AES-256 R=6 `{ userPassword, ownerPassword, permissions }` (mutually exclusive with `pdfa`) |
| `sign` *(extension)* | `undefined` | External PAdES `/ByteRange` signing hook `(digestSha256: Uint8Array) => Promise<Uint8Array>` |
| `imageQuality` / `maxImageDpi` *(extension)* | `undefined` | JPEG re-encoding quality (`1..=101`) and print DPI downsampling for oversized photos |
| `security` *(extension)* | Secure defaults | `AssetSecurityOptions`: blocks SSRF/IMDS/private IPs, jails `file://`, caps redirects/bytes/concurrency |
| `onWarning` *(extension)* | `undefined` | Structured `RenderWarning` callback for blocked/failed remote assets, unsupported JS notices, characters no font can draw (`missing_glyph`; with `pdfa` they are drawn as a replacement character and kept in `/ActualText`), or tables whose last columns are cut off because they are wider than the page (`table_overflow`). The last two come at most once per render |
| `maxMemoryBytes` *(extension)* | `undefined` | Largest size of the engine's memory. A document that needs more rejects with `PDFMemoryLimitError` (see [Memory](#memory)) |

### Memory

The engine's memory grows with the document and does not shrink until the process or isolate ends. These are sizes after one render on a laptop, for the `.wasm` memory alone. The runtime, the HTML string and the returned PDF come on top.

| Document | HTML | Engine memory | With `tagged: false` | Time |
|---|---|---|---|---|
| Small page | 1 KB | 8 MiB | 8 MiB | 0.1 s |
| 1,000 long paragraphs | 1 MB | 25 MiB | 25 MiB | 0.4 s |
| 4,000 long paragraphs | 4 MB | 79 MiB | 79 MiB | 1.2 s |
| 5,000 table rows, 4 columns | 0.4 MB | 39 MiB | 23 MiB | 0.4 s |
| 10,000 table rows, 4 columns | 0.8 MB | 74 MiB | 43 MiB | 0.7 s |
| 32,000 one-line paragraphs | 0.7 MB | 80 MiB | 78 MiB | 0.8 s |

The number of elements matters more than the number of characters. For data exports in 128 MB, `tagged: false` saves the most, but it leaves out the structure that screen readers use.

Set `maxMemoryBytes` to answer large documents yourself instead of having the platform stop the process:

```ts
import { pdf, PDFMemoryLimitError } from "@pdfs/lambda-pdf"; // or "@pdfs/lambda-pdf/workers"

try {
  return new Response(await pdf(html, { maxMemoryBytes: 80 * 1024 * 1024 }));
} catch (err) {
  if (err instanceof PDFMemoryLimitError) {
    return new Response("Document too large", { status: 413 });
  }
  throw err;
}
```

### Supported `Page`, `Browser` & Engine APIs

- `launch(options?)`, `Browser`: `newPage()`, `pages()`, `close()`, `connected`, `isConnected()`, `[Symbol.asyncDispose]()`
- `Page`: `setContent()`, `goto()` (`about:blank`, `data:`, `file://`, `http(s)://`, `referer`, `referrerPolicy`), `addStyleTag()`, `addFont()` (TTF/OTF/WOFF2/WOFF1, weight ranges & `unicodeRanges`), `setExtraHTTPHeaders()`, `setUserAgent()`, `setCookie()`, `setJavaScriptEnabled()`, `setDefaultNavigationTimeout()`, `emulateMediaType()`, `emulateMediaFeatures()`, `setViewport()`, `viewport()`, `setDefaultTimeout()`, `getDefaultTimeout()`, `pdf()`, `createPDFStream()`, `content()`, `title()`, `url()`, `close()`, `isClosed()`, `[Symbol.asyncDispose]()`
- Workers (`@pdfs/lambda-pdf/workers`): `init(wasmModule)`, `pdf()`, `createPDFStream()`, `launch()` — zero inline base64 Wasm, zero `nodejs_compat`
- Optional Native Hook (`@pdfs/lambda-pdf`): `registerNativeRenderer()`, `hasNativeRenderer()` + standalone [`native/`](./native/README.md) Rust cdylib crate & [`native/index.mjs`](./native/index.mjs) loader

### HTML, CSS, Vector & Typography Coverage

- **Tailwind CSS v3/v4 & Modern CSS:** CSS backslash identifier unescaping (`.w-1\/2`, `.print\:hidden`, `.w-\[200px\]`), `@layer` (Cascade L5), `@property`, native CSS nesting, `oklch()`/`oklab()`/`hwb()`/`color-mix()`, `:is()`/`:where()`/`:not()`/`:has()`, `@media (width >= ...)`, `calc()` with `%`, `min()`/`max()`/`clamp()`, logical properties (`margin-inline`, `padding-block`, etc.), `%` on `border-radius`/`translate`/`padding`, `<html>` `rem` scaling
- **Layout, Tables, Forms & Print Pagination:** Flexbox & CSS Grid (`taffy`, `grid-column: 1/-1`, `auto-fit`/`auto-fill`, `aspect-ratio`), HTML tables with `colspan` + `rowspan` + `border-collapse` + `<colgroup>`/`<caption>` + repeating `<thead>`/`<tfoot>`, true `/Subtype /Form` XObject reuse, `::before`/`::after`, `position: fixed`, `break-before`/`break-after: avoid`, `orphans`/`widows`, `@page :first`/`:left`/`:right` + `@page` margin boxes (`@top-left`..`@bottom-right`, `counter(page)`/`counter(pages)`), form controls (`<input>`, `<select>`, `<textarea>`, `<button>`, `<progress>`, `<meter>`, `<details>`, `[hidden]`), `text-overflow: ellipsis`, `box-shadow: inset`, 180+ HTML5 entities
- **Graphics & Media:** Native vector inline `<svg>` & `data:image/svg+xml` (`<defs>`/`<use>`/`<symbol>`, `<clipPath>`, `<marker>`, embedded `<style>`, `<image>`, paths/arcs, gradients, HarfBuzz/BiDi `<text>`), **WebP** (with EXIF auto-orientation), PNG, JPEG, GIF, `<picture>`/`srcset`, `imageQuality` & `maxImageDpi` downsampling, `linear-gradient()` & `radial-gradient()`
- **Typography & Global Scripts:** Pure-Rust HarfBuzz (`rustybuzz`) + UAX #9 BiDi (`unicode-bidi`) for Arabic, Hebrew, Devanagari/Indic, Thai, CJK kinsoku line breaking (`word-break`, `overflow-wrap`, `&shy;`), first-line and hanging `text-indent`, `tabular-nums`/`font-feature-settings`, variable fonts (`fvar`/`wght`), multi-font fallback itemization, Google Fonts `unicode-range` subset filtering, and searchable `alloc_run_text_pos` PDF text — while keeping plain ASCII LTR on a zero-overhead `[f32; 95]` fast path
- **Security Built-In:** SSRF/IMDS/private-IP blocking, manual redirect validation, streaming asset byte/count/concurrency caps, `file://` directory jail, WOFF2/WebP/CSS-Grid decompression & OOM bomb guards, and safe PDF `/URI` scheme filtering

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
deno task test:workers                                  # Real Cloudflare workerd
node --test tests/node_smoke.test.mjs                   # Native Node.js ESM smoke test
deno task bench                                         # Full multi-engine benchmark suite
deno publish --dry-run --allow-dirty                    # Verify JSR package & slow-types
```

## CI, JSR & npm Publishing

This repository includes GitHub Actions workflows in `.github/workflows/ci.yml`, `.github/workflows/publish.yml` (OIDC trusted publishing to [`https://jsr.io/@pdfs/lambda-pdf`](https://jsr.io/@pdfs/lambda-pdf)), `.github/workflows/publish-npm.yml` (OIDC trusted publishing to [`https://www.npmjs.com/package/@pdfs/lambda-pdf`](https://www.npmjs.com/package/@pdfs/lambda-pdf), with native `./wasm` & `./wasm-lite` exports), and `.github/workflows/pages.yml` (GitHub Pages deployment). Every push/tag builds the Wasm bundle, enforces the `< 18 MB` JSR ceiling, `<= 120 KB` max Wasm function guard, and a size budget for each `.wasm`, and runs Rust, Deno, `workerd`, and Node.js tests.

## Support

<a href="https://buymecompute.dev/support/#eyJ2ZXJzaW9uIjoyLCJuYW1lIjoiTHXDrXMiLCJmb3IiOiJJZ25pcyIsImJhZGdlIjp7InByZXNldCI6ImdhbGxlcnkiLCJ0ZXh0IjoiQnV5IG1lIGNvbXB1dGUiLCJiYWNrZ3JvdW5kIjoiIzI4NDllYyIsImluayI6IiNmZmZmZmYiLCJzaGFwZSI6InBpbGwiLCJkZXB0aCI6ZmFsc2UsImdhbGxlcnkiOiJjcHUifSwibWV0aG9kcyI6W3sidHlwZSI6ImJtYWMiLCJ2YWx1ZSI6Imh0dHBzOi8vYnV5bWVhY29mZmVlLmNvbS9sdWlzZmVsaXBlbHVpczQ5In1dfQ"><img src="https://buymecompute.dev/gallery/6x/cpu.png" alt="Buy Me Compute (cpu badge)" width="194" height="195" /></a>

## License

MIT — see [`LICENSE`](./LICENSE). Embedded font licenses are documented in [`assets/fonts/LICENSES.txt`](./assets/fonts/LICENSES.txt).
