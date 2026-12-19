---
name: migrate-puppeteer-to-lambda-pdf
description: Migrate HTML-to-PDF generation in a TypeScript/JavaScript project from Puppeteer (or puppeteer-core + @sparticuz/chromium) to @pdfs/lambda-pdf in one prompt. Use when the user wants to replace Puppeteer PDF generation with lambda-pdf for AWS Lambda, serverless, Deno, or Node.js without Chromium.
---

# Migrate Puppeteer PDF Generation to `@pdfs/lambda-pdf`

Replace heavy headless Chromium (`puppeteer`, `puppeteer-core`, `@sparticuz/chromium`, `chrome-aws-lambda`) with `@pdfs/lambda-pdf` — a lightweight, Skia-in-WebAssembly drop-in replacement that runs natively in AWS Lambda, Node.js 18+, Deno, and Bun with zero Chromium binaries or system fonts.

## Step 1: Audit All Puppeteer Usage in the Target Repo

Search the repository for imports and references to `puppeteer`, `puppeteer-core`, `@sparticuz/chromium`, `chrome-aws-lambda`, `executablePath`, `page.pdf`, and `page.createPDFStream`.

Classify every call site before editing:

1. **Drop-in compatible (migrate directly):**
   - `puppeteer.launch(...)` -> `browser.newPage()` -> `page.setContent(html)` / `page.goto(url)` -> `page.addStyleTag(...)` -> `page.emulateMediaType(...)` -> `page.emulateMediaFeatures(...)` -> `page.setViewport(...)` -> `page.pdf(options)` / `page.createPDFStream(options)` -> `page.close()` / `browser.close()`.
   - All 18 Puppeteer `PDFOptions` properties (`format`, `width`, `height`, `landscape`, `scale`, `margin`, `printBackground`, `omitBackground`, `pageRanges`, `preferCSSPageSize`, `displayHeaderFooter`, `headerTemplate`, `footerTemplate`, `path`, `tagged`, `outline`, `timeout`, `waitForFonts`).
2. **Requires a small refactor (handle explicitly, do NOT silently break):**
   - **Client-side JS / SPA hydration (`page.evaluate()`, `page.waitForSelector()`, `page.click()`, React/Vue client rendering):** `@pdfs/lambda-pdf` renders HTML/CSS statically with Skia and does **not** execute JavaScript. Refactor these call sites to render the final HTML string server-side first (e.g., template literals, Handlebars/EJS, `react-dom/server`'s `renderToStaticMarkup`), then pass it to `page.setContent(html)` or `pdf(html, options)`.
   - **External stylesheets/images/fonts behind auth or private networks:** Inline them into `<style>`, `data:` URIs, `page.addStyleTag({ content })`, or `page.addFont({ family, data })`.
   - **Non-PDF Puppeteer features (`page.screenshot()`, browser scraping, form automation):** Flag these to the user immediately and keep Puppeteer only for non-PDF code paths (or confirm before removing Puppeteer).

## Step 2: Swap Dependencies

Depending on the project's runtime and package manager:

- **Deno (`deno.json`):**
  ```sh
  deno add jsr:@pdfs/lambda-pdf
  ```
  Remove `puppeteer`, `puppeteer-core`, and `@sparticuz/chromium` from `deno.json` imports.
- **Node.js / npm / pnpm / yarn / Bun (`package.json`):**
  ```sh
  npx jsr add @pdfs/lambda-pdf
  # or: pnpm dlx jsr add @pdfs/lambda-pdf / bunx jsr add @pdfs/lambda-pdf
  ```
  Remove `puppeteer`, `puppeteer-core`, `@sparticuz/chromium`, and `chrome-aws-lambda` from `package.json` (plus any Lambda layers / Docker Chromium installs / `--no-sandbox` launch flags if no longer needed).

## Step 3: Migrate the Code

Choose the cleanest migration style for each call site:

### Option A: Minimal-diff Drop-In Replacement (Keep `Browser`/`Page` structure)

```diff
- import puppeteer from "puppeteer-core";
- import chromium from "@sparticuz/chromium";
+ import puppeteer from "@pdfs/lambda-pdf";

- const browser = await puppeteer.launch({
-   args: chromium.args,
-   executablePath: await chromium.executablePath(),
-   headless: true,
- });
+ const browser = await puppeteer.launch();
  const page = await browser.newPage();
  await page.setContent(html, { waitUntil: "networkidle0" });
  const pdfBuffer = await page.pdf({
    format: "A4",
    printBackground: true,
    margin: { top: "20mm", right: "15mm", bottom: "20mm", left: "15mm" },
  });
  await browser.close();
```

### Option B: Idiomatic Serverless Functional API (Recommended for AWS Lambda)

When the code only renders HTML to a PDF buffer or stream, simplify directly to `pdf()` or `createPDFStream()`:

```ts
import { pdf, type PDFOptions } from "@pdfs/lambda-pdf";

const options: PDFOptions = {
  format: "A4",
  printBackground: true,
  displayHeaderFooter: true,
  headerTemplate: `<div style="font-size:9px;text-align:right;width:100%;padding:0 16px;"><span class="title"></span></div>`,
  footerTemplate: `<div style="font-size:9px;text-align:center;width:100%;">Page <span class="pageNumber"></span> of <span class="totalPages"></span></div>`,
  margin: { top: "20mm", right: "15mm", bottom: "20mm", left: "15mm" },
};

const pdfBytes: Uint8Array = await pdf(html, options);
```

### Key Behavioral Details to Preserve

- `printBackground` defaults to `false` (exact Puppeteer parity). Keep `printBackground: true` if templates rely on background colors/gradients.
- `page.pdf()` uses `@media print` by default unless `await page.emulateMediaType("screen")` is called first.
- `Buffer.from(pdfBytes)` can be used if downstream Node.js/Lambda code strictly expects a Node `Buffer` (note: `Uint8Array` is already accepted by `fs.writeFile`, `Response`, S3 SDK `PutObjectCommand`, and API Gateway base64 encoding).
- For AWS Lambda deployment configs (SAM, CDK, Serverless Framework, Dockerfile): remove Chromium Lambda layers, remove `/tmp` font hacks, and optionally lower Lambda memory/timeout settings once verified.
- For custom brand or non-Latin (CJK/Arabic) fonts, pass TTF/OTF bytes via `page.addFont({ family, data, weight, italic })` or inline `@font-face` `data:` URIs.

## Step 4: Verify the Migration

1. Run the project's typechecker, linter, and test suite.
2. Generate at least one representative PDF from the project's real HTML template and verify:
   - Output starts with `%PDF-` and is non-empty.
   - Expected page count, paper dimensions, margins, headers/footers, and text extraction (`pdfinfo` / `pdftotext` if available) match the previous Puppeteer output.
   - Visually inspect rendered pages (`pdftoppm -png`) for any layout differences (e.g., unsupported CSS like `backdrop-filter` or `position: sticky`).
3. Report to the user: files changed, removed Chromium dependencies/layers, any unsupported Puppeteer calls that were refactored or flagged, and test results.
