---
name: migrate-puppeteer-to-lambda-pdf
description: Migrate HTML-to-PDF generation in a TypeScript/JavaScript project from Puppeteer (or puppeteer-core + @sparticuz/chromium) to @pdfs/lambda-pdf (v0.8.7) in one prompt. Use when replacing Puppeteer PDF generation for AWS Lambda, Cloudflare Workers, Deno, Node.js, or Bun without Chromium.
---

# Migrate Puppeteer PDF Generation to `@pdfs/lambda-pdf` (`v0.8.7`)

Replace heavy headless Chromium (`puppeteer`, `puppeteer-core`, `@sparticuz/chromium`, `chrome-aws-lambda`) with `@pdfs/lambda-pdf` — a lightweight, Skia-in-WebAssembly drop-in replacement that runs natively in **AWS Lambda, Cloudflare Workers (Free & Paid, zero `nodejs_compat`), Node.js 18+, Deno, and Bun** with zero Chromium binaries or system fonts.

## Step 1: Audit All Puppeteer Usage in the Target Repo

Search the repository for imports and references to `puppeteer`, `puppeteer-core`, `@sparticuz/chromium`, `chrome-aws-lambda`, `executablePath`, `page.pdf`, and `page.createPDFStream`.

Classify every call site before editing:

1. **Drop-in compatible (migrate directly):**
   - `puppeteer.launch(...)` -> `browser.isConnected()` / `browser.connected` -> `browser.newPage()` -> `page.setExtraHTTPHeaders(...)` -> `page.setUserAgent(...)` -> `page.setCookie(...)` -> `page.setDefaultTimeout(...)` -> `page.setDefaultNavigationTimeout(...)` -> `page.setJavaScriptEnabled(false)` -> `page.setContent(html)` / `page.goto(url, { referer, referrerPolicy })` -> `page.addStyleTag(...)` -> `page.emulateMediaType(...)` -> `page.emulateMediaFeatures(...)` -> `page.setViewport(...)` -> `page.pdf(options)` / `page.createPDFStream(options)` -> `page.close()` / `browser.close()`.
   - All 18 Puppeteer `PDFOptions` properties (`format`, `width`, `height`, `landscape`, `scale`, `margin`, `printBackground`, `omitBackground`, `pageRanges`, `preferCSSPageSize`, `displayHeaderFooter`, `headerTemplate`, `footerTemplate`, `path`, `tagged`, `outline`, `timeout`, `waitForFonts`), plus `@pdfs/lambda-pdf` extensions (`metadata`, `imageQuality`, `maxImageDpi`, `attachments`, `encryption`, `sign`, `security`, `onWarning`).
   - Modern HTML/CSS & Media natively supported without Chromium:
     - **Tailwind CSS v3 & v4** (`@layer`, CSS nesting, `oklch()`/`oklab()`/`color-mix()`, `calc()`, `var()`, `aspect-ratio`, `:where()`/`:is()`/`:not()`, Flexbox, CSS Grid, `box-shadow`, gradients, CSS counters, `@page` margin boxes).
     - **Web Fonts & Internationalization:** Google Fonts CSS2 (`unicode-range` selective fetching, WOFF2/WOFF1/TTF/OTF, variable `wght` fonts), HarfBuzz (`rustybuzz`) OpenType shaping, UAX #9 BiDi RTL/mixed scripts (Arabic, Hebrew, Indic, Thai, CJK via custom fonts).
     - **Vector & Raster Media:** Native vector inline `<svg>` and `<img src="*.svg">` (Crisp PDF paths, not rasterized bitmaps), WebP, PNG, JPEG, GIF, `<picture>`/`srcset`, CSS `background-image`.
2. **Requires a small refactor (handle explicitly, do NOT silently break):**
   - **Client-side JS / SPA hydration (`page.evaluate()`, `page.waitForSelector()`, `page.click()`, React/Vue client rendering):** `@pdfs/lambda-pdf` renders HTML/CSS statically with Skia and does **not** execute JavaScript (`page.setJavaScriptEnabled(true)` emits an `onWarning` notice). Refactor these call sites to render the final HTML string server-side first (e.g., template literals, Handlebars/EJS, `react-dom/server`'s `renderToStaticMarkup`), then pass it to `page.setContent(html)` or `pdf(html, options)`.
   - **Authenticated or private-network subresources:** Pass auth headers/cookies via `page.setExtraHTTPHeaders()` / `page.setCookie()`, configure `security: { allowedHosts: [...] }` if intentionally fetching internal/loopback services (private IPs are blocked by default for SSRF defense!), or inline assets via `<style>`, `data:` URIs, `page.addStyleTag({ content })`, or `page.addFont({ family, data })`.
   - **Non-PDF Puppeteer features (`page.screenshot()`, browser scraping, form automation):** Flag these to the user immediately and keep Puppeteer only for non-PDF code paths (or confirm before removing Puppeteer).

## Step 2: Swap Dependencies

Depending on the project's runtime and package manager:

- **Deno (`deno.json`):**
  ```sh
  deno add jsr:@pdfs/lambda-pdf
  ```
- **Node.js / Cloudflare Workers / npm / pnpm / yarn / Bun (`package.json`):**
  ```sh
  npm install @pdfs/lambda-pdf
  # or via JSR: npx jsr add @pdfs/lambda-pdf
  ```
  Remove `puppeteer`, `puppeteer-core`, `@sparticuz/chromium`, and `chrome-aws-lambda` from `package.json` (plus Chromium Lambda layers, Docker `chromium` installs, and `--no-sandbox` launch flags if no longer needed).

## Step 3: Migrate the Code

### Option A: Minimal-Diff Drop-In Replacement (Keep `Browser`/`Page` structure)

```diff
- import puppeteer from "puppeteer-core";
- import chromium from "@sparticuz/chromium";
+ import puppeteer from "@pdfs/lambda-pdf";

- const browser = await puppeteer.launch({
-   args: chromium.args,
-   executablePath: await chromium.executablePath(),
-   headless: true,
- });
+ const browser = await puppeteer.launch({
+   onWarning: (w) => console.warn(`[lambda-pdf:${w.code}] ${w.message}`),
+ });
  const page = await browser.newPage();
  await page.setExtraHTTPHeaders({ Authorization: "Bearer token" });
  await page.setContent(html, { waitUntil: "networkidle0" });
  const pdfBytes = await page.pdf({
    format: "A4",
    printBackground: true,
    margin: { top: "20mm", right: "15mm", bottom: "20mm", left: "15mm" },
  });
  await browser.close();
```

### Option B: Idiomatic Functional API (AWS Lambda, Node.js, Deno, Bun)

```ts
import { pdf, type PDFOptions } from "@pdfs/lambda-pdf";

const options: PDFOptions = {
  format: "A4",
  printBackground: true,
  displayHeaderFooter: true,
  headerTemplate: `<div style="font-size:9px;text-align:right;width:100%;padding:0 16px;"><span class="title"></span></div>`,
  footerTemplate: `<div style="font-size:9px;text-align:center;width:100%;">Page <span class="pageNumber"></span> of <span class="totalPages"></span></div>`,
  margin: { top: "20mm", right: "15mm", bottom: "20mm", left: "15mm" },
  imageQuality: 85,
  maxImageDpi: 150,
  onWarning: (w) => console.warn(`[lambda-pdf:${w.code}] ${w.message}`),
};

const pdfBytes: Uint8Array = await pdf(html, options);
```

### Option C: Cloudflare Workers (Zero `nodejs_compat`)

Use `@pdfs/lambda-pdf/workers` with a static `.wasm` import so Wrangler bundles only ~14 KB JS + the compiled Wasm module (choose `@pdfs/lambda-pdf/wasm` for full embedded Sans/Serif/Mono or the smaller `@pdfs/lambda-pdf/wasm-lite` with Sans only, if you add your own fonts). Recommend the Workers Paid plan: the Free plan allows 10 ms of CPU per request and a styled invoice takes about 20 ms. Size is not the limit (64 MiB uncompressed on both plans):

```ts
// npm package only. Installed from JSR, import "../node_modules/@pdfs/lambda-pdf/_wasm/lambda_pdf_wasm.wasm" instead.
import wasm from "@pdfs/lambda-pdf/wasm-lite"; // or "@pdfs/lambda-pdf/wasm"
import { init, pdf } from "@pdfs/lambda-pdf/workers";

init(wasm); // Safe at global scope (lazy instantiation on first fetch)

export default {
  async fetch(): Promise<Response> {
    const bytes = await pdf("<h1>Invoice #1042</h1>", {
      format: "A4",
      printBackground: true,
    });
    return new Response(bytes, {
      headers: { "content-type": "application/pdf" },
    });
  },
};
```

### Enterprise PDF Features (`v0.8.6+`)

- **PDF/A-3b + Factur-X / ZUGFeRD XML attachments:**
  ```ts
  await pdf(html, {
    format: "A4",
    metadata: { title: "Invoice #1042", pdfa: "3b" },
    attachments: [{
      name: "factur-x.xml",
      data: xmlString,
      mimeType: "text/xml",
      relationship: "Alternative",
    }],
  });
  ```
- **PDF/UA-1 Accessibility:** set `metadata: { title: "Accessible Report", pdfua: true }` (automatically enables tagged structure tree, `/ViewerPreferences /DisplayDocTitle`, `/Tabs /S`, and `pdfuaid:part=1` XMP).
- **PDF 2.0 AES-256 (R=6) Encryption:** pass `encryption: { userPassword, ownerPassword, permissions: { printing: "highResolution", copying: false } }` (cannot be combined with `metadata.pdfa`).
- **PAdES External Digital Signatures:** pass `sign: async (digestSha256: Uint8Array) => cmsDerBytes` to sign via AWS KMS / HSM without shifting PDF `/ByteRange` offsets.

### Critical Behavioral & Runtime Details (Do Not Miss!)

1. **CRITICAL Node.js / Lambda Gotcha — `Uint8Array.toString("base64")` Silent Corruption!**
   `page.pdf()` and `pdf()` return a standard `Uint8Array`, **NOT** a Node.js `Buffer` (just like Puppeteer v22+).
   Calling `pdfBytes.toString("base64")` on a `Uint8Array` silently ignores `"base64"` and produces `"37,80,68,70,..."` CSV bytes, corrupting API Gateway / Lambda base64 responses!
   - **Wrong:** `pdfBytes.toString("base64")`
   - **Right:** `Buffer.from(pdfBytes).toString("base64")`
   Always audit every `.toString("base64")` or `Buffer.isBuffer(...)` call site when migrating from older Puppeteer!
2. **`printBackground` defaults to `false`** (exact Puppeteer parity). Keep `printBackground: true` if templates rely on background colors, badges, or gradients.
3. **`@media print` is active by default** during `page.pdf()` unless `await page.emulateMediaType("screen")` is called first.
4. **SSRF Protection (`AssetSecurityOptions`) is ON by default (`blockPrivateIPs: true`, `allowFileAccess: false`):**
   If a template fetches assets from `localhost`, `127.0.0.1`, or internal VPC services, pass `security: { allowedHosts: ["127.0.0.1"] }` (or `blockPrivateIPs: false` only for trusted internal HTML). Attach `onWarning` to surface blocked or 404 subresources immediately instead of debugging silently missing images/CSS.
5. **Custom Fonts:** Pass TTF, OTF, WOFF1, or WOFF2 bytes via `page.addFont({ family, data, weight, weightMax, italic, unicodeRanges })`, `@font-face` `data:` URIs, or remote Google Fonts `<link>` stylesheets.
6. **AWS Lambda / Infra Cleanup:** Remove Chromium Lambda layers, remove `/tmp` font hacks, and right-size Lambda memory/timeout (most workloads drop from 1024–2048 MB to 256–512 MB).

## Step 4: Verify the Migration

1. Run the project's typechecker, linter, and test suite.
2. Search the migrated diff for any remaining `.toString("base64")` calls on `pdfBytes` and replace them with `Buffer.from(pdfBytes).toString("base64")`.
3. Generate at least one representative PDF from the project's real HTML template (with `onWarning` enabled) and verify:
   - Output starts with `%PDF-` and is non-empty, with zero unexpected `onWarning` diagnostics.
   - Expected page count, paper dimensions, margins, headers/footers, and text extraction (`pdfinfo` / `pdftotext` if available) match the previous Puppeteer output.
   - Visually inspect rendered pages (`pdftoppm -png`) for any layout differences (e.g., unsupported CSS like `backdrop-filter` or `position: sticky`).
4. Report to the user: files changed, removed Chromium dependencies/layers, any refactored JS/base64 call sites, and test results.
