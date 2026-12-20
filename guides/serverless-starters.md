# `@pdfs/lambda-pdf` (`v0.8.7`) — Serverless & Edge Starter Templates

Production-ready, copy-paste starter templates for **AWS Lambda**, **Cloudflare Workers (Hono)**, **Google Cloud Run Functions (2nd gen)**, **Azure Functions v4**, **Next.js App Router / Vercel**, and **One-Prompt Puppeteer Migration**.

Every snippet below is verified against the actual `@pdfs/lambda-pdf` `v0.8.7` public API (`mod.ts`, `workers.ts`, `src/types.ts`).

---

## 1. AWS Lambda (Node.js 22 `arm64`, 128–256 MB)

`@pdfs/lambda-pdf` survives **128 MB AWS Lambda** at **92.1 MB peak PSS** (`35.9 MB` headroom; Chromium OOMs at `173.7 MB`). We recommend **256 MB `arm64`** in production for fast CPU allocation and comfortable headroom (~**$0.28 / 1M PDFs** including August 2025 INIT billing).

> **Region note:** Never hardcode an AWS Region. Always deploy into your project's selected AWS Region (check **AWS Settings > View all projects > Overview > Additional Info > Region**, or `~/.aws/config`).

### `package.json`

```json
{
  "name": "lambda-pdf-aws-starter",
  "type": "module",
  "dependencies": {
    "@pdfs/lambda-pdf": "^0.8.7"
  }
}
```

### `index.mjs` (Function URL or API Gateway HTTP API)

```js
import { pdf } from "@pdfs/lambda-pdf";

export const handler = async (event) => {
  const payload = event.body
    ? JSON.parse(
        event.isBase64Encoded
          ? Buffer.from(event.body, "base64").toString("utf8")
          : event.body,
      )
    : {};

  const html =
    payload.html ??
    `<!doctype html>
    <html>
      <body style="font-family:sans-serif;color:#0f172a;">
        <h1>Invoice #1042</h1>
        <p>Rendered on AWS Lambda arm64 without Chromium.</p>
      </body>
    </html>`;

  const pdfBytes = await pdf(html, {
    format: "A4",
    printBackground: true,
    margin: { top: "20mm", right: "15mm", bottom: "20mm", left: "15mm" },
    displayHeaderFooter: true,
    footerTemplate:
      `<div style="font-size:9px;width:100%;text-align:center;color:#64748b;">` +
      `Page <span class="pageNumber"></span> of <span class="totalPages"></span>` +
      `</div>`,
    imageQuality: 85,
    maxImageDpi: 150,
    onWarning: (w) => console.warn(`[lambda-pdf:${w.code}] ${w.message}`),
  });

  return {
    statusCode: 200,
    headers: {
      "content-type": "application/pdf",
      "content-disposition": 'inline; filename="document.pdf"',
    },
    isBase64Encoded: true,
    // CRITICAL: pdf() returns Uint8Array, NOT Buffer.
    // Never call pdfBytes.toString("base64") — always wrap in Buffer.from()!
    body: Buffer.from(pdfBytes).toString("base64"),
  };
};
```

### AWS SAM (`template.yaml`)

```yaml
AWSTemplateFormatVersion: "2010-09-09"
Transform: AWS::Serverless-2016-10-31
Description: "@pdfs/lambda-pdf Node.js 22 arm64 PDF renderer"

Resources:
  RenderPdfFunction:
    Type: AWS::Serverless::Function
    Properties:
      CodeUri: .
      Handler: index.handler
      Runtime: nodejs22.x
      Architectures:
        - arm64
      MemorySize: 256 # 128 MB also works (92.1 MB PSS); 256 MB gives 2x vCPU + headroom
      Timeout: 15
      FunctionUrlConfig:
        AuthType: AWS_IAM # Or NONE if intentionally public behind auth/WAF

Outputs:
  FunctionUrl:
    Value: !GetAtt RenderPdfFunctionUrl.FunctionUrl
```

Deploy to your selected AWS Region:

```sh
sam build
sam deploy \
  --region <your-project-region> \
  --stack-name lambda-pdf-starter \
  --capabilities CAPABILITY_IAM \
  --resolve-s3
```

### AWS CDK (TypeScript Construct)

```ts
import * as cdk from "aws-cdk-lib";
import * as lambda from "aws-cdk-lib/aws-lambda";
import { NodejsFunction, OutputFormat } from "aws-cdk-lib/aws-lambda-nodejs";
import type { Construct } from "constructs";

export class PdfStack extends cdk.Stack {
  constructor(scope: Construct, id: string, props?: cdk.StackProps) {
    super(scope, id, props);

    new NodejsFunction(this, "RenderPdf", {
      entry: "src/index.ts",
      handler: "handler",
      runtime: lambda.Runtime.NODEJS_22_X,
      architecture: lambda.Architecture.ARM_64,
      memorySize: 256,
      timeout: cdk.Duration.seconds(15),
      bundling: {
        format: OutputFormat.ESM,
        // Keep @pdfs/lambda-pdf external so Node loads the adjacent .wasm directly
        // from disk (saves ~30 MB RAM vs bundling the inline base64 fallback).
        nodeModules: ["@pdfs/lambda-pdf"],
      },
    });
  }
}
```

---

## 2. Cloudflare Workers (Hono + `wasm-lite`, Zero `nodejs_compat`)

Uses the dedicated `@pdfs/lambda-pdf/workers` entrypoint + static `@pdfs/lambda-pdf/wasm-lite` import (**2.442 MiB** gzipped total upload = **571 KB headroom** under the 3 MiB Free upload cap, **zero `nodejs_compat`**).

> **Free vs Paid CPU note:** Cloudflare Workers Free caps active CPU at **10 ms/request** (enough for Tier 1 labels at `~9 ms`). Styled invoices (`17–21.5 ms` warm) and multi-page reports (`38–105 ms`) should deploy on **Workers Paid ($5/mo, up to 5 min CPU)**.

### Install

```sh
npm install hono @pdfs/lambda-pdf
npm install -D wrangler @cloudflare/workers-types
```

### `wrangler.toml`

```toml
name = "hono-lambda-pdf"
main = "src/index.ts"
compatibility_date = "2025-07-01"
compatibility_flags = [] # Zero nodejs_compat required!

[[rules]]
type = "CompiledWasm"
globs = ["**/*.wasm"]
fallthrough = true
```

### `src/index.ts`

```ts
import { Hono } from "hono";
import wasm from "@pdfs/lambda-pdf/wasm-lite.wasm"; // or "@pdfs/lambda-pdf/wasm" for Serif/Mono/Italic
import { init, pdf, type PDFOptions } from "@pdfs/lambda-pdf/workers";

// Top-level safe: registers the pre-compiled WebAssembly.Module lazily (<1 ms startup).
init(wasm);

const app = new Hono();

app.post("/pdf", async (c) => {
  const { html, options } = await c.req.json<{
    html: string;
    options?: PDFOptions;
  }>();

  if (!html || typeof html !== "string") {
    return c.json({ error: "Missing non-empty `html` string." }, 400);
  }

  const t0 = performance.now();
  const bytes = await pdf(html, {
    format: "A4",
    printBackground: true,
    ...options,
    onWarning: (w) => console.warn(`[lambda-pdf:${w.code}] ${w.message}`),
  });
  const renderMs = (performance.now() - t0).toFixed(2);

  return new Response(new Uint8Array(bytes), {
    status: 200,
    headers: {
      "content-type": "application/pdf",
      "content-disposition": 'inline; filename="document.pdf"',
      "x-render-ms": renderMs,
    },
  });
});

export default app;
```

Deploy:

```sh
npx wrangler deploy
```

---

## 3. Google Cloud Run Functions (2nd Gen) / Cloud Run

Runs on standard Node.js 22 (`256 MiB` RAM) with zero Dockerfile or Chromium packages. Fits inside Google Cloud's 2M invocations/month free tier.

### `package.json`

```json
{
  "name": "gcp-lambda-pdf-starter",
  "type": "module",
  "main": "index.mjs",
  "dependencies": {
    "@google-cloud/functions-framework": "^3.4.0",
    "@pdfs/lambda-pdf": "^0.8.7"
  }
}
```

### `index.mjs`

```js
import functions from "@google-cloud/functions-framework";
import { pdf } from "@pdfs/lambda-pdf";

functions.http("renderPdf", async (req, res) => {
  if (req.method !== "POST") {
    res.status(405).send("Use POST with JSON { html, options }.");
    return;
  }

  const { html, options } = req.body ?? {};
  if (typeof html !== "string" || html.length === 0) {
    res.status(400).json({ error: "Request body must include non-empty `html`." });
    return;
  }

  try {
    const bytes = await pdf(html, {
      format: "A4",
      printBackground: true,
      ...options,
      onWarning: (w) => console.warn(`[lambda-pdf:${w.code}] ${w.message}`),
    });

    res.setHeader("content-type", "application/pdf");
    res.setHeader("content-disposition", 'inline; filename="document.pdf"');
    res.status(200).send(Buffer.from(bytes));
  } catch (err) {
    res.status(500).json({ error: err instanceof Error ? err.message : String(err) });
  }
});
```

### Deploy (`gcloud`)

```sh
gcloud functions deploy renderPdf \
  --gen2 \
  --runtime=nodejs22 \
  --region=<your-gcp-region> \
  --source=. \
  --entry-point=renderPdf \
  --trigger-http \
  --memory=256Mi \
  --timeout=30s
```

---

## 4. Azure Functions v4 (Consumption Plan)

Headless Chromium routinely OOMs or fails sandbox checks under Azure Functions Consumption Plan's 1.5 GB cap. `@pdfs/lambda-pdf` stays under `~95 MB` PSS with zero native dependencies.

### `package.json`

```json
{
  "name": "azure-lambda-pdf-starter",
  "type": "module",
  "main": "src/functions/*.mjs",
  "dependencies": {
    "@azure/functions": "^4.6.0",
    "@pdfs/lambda-pdf": "^0.8.7"
  }
}
```

### `host.json`

```json
{
  "version": "2.0",
  "extensionBundle": {
    "id": "Microsoft.Azure.Functions.ExtensionBundle",
    "version": "[4.*, 5.0.0)"
  }
}
```

### `src/functions/renderPdf.mjs`

```js
import { app } from "@azure/functions";
import { pdf } from "@pdfs/lambda-pdf";

app.http("renderPdf", {
  methods: ["POST"],
  authLevel: "function",
  handler: async (request, context) => {
    const body = await request.json().catch(() => ({}));
    if (typeof body.html !== "string" || body.html.length === 0) {
      return { status: 400, jsonBody: { error: "Missing `html` string." } };
    }

    const bytes = await pdf(body.html, {
      format: "A4",
      printBackground: true,
      ...body.options,
      onWarning: (w) => context.warn(`[lambda-pdf:${w.code}] ${w.message}`),
    });

    return {
      status: 200,
      headers: {
        "content-type": "application/pdf",
        "content-disposition": 'inline; filename="document.pdf"',
      },
      body: bytes,
    };
  },
});
```

---

## 5. Next.js App Router / Vercel Serverless Function

Render React components to static HTML using `react-dom/server` (`renderToStaticMarkup`), then pass the HTML string directly to `pdf()` inside a Node.js Route Handler — zero Playwright/Chromium cold-start bloat and well within Vercel's serverless bundle limit.

### `next.config.ts`

Mark `@pdfs/lambda-pdf` as an external server package so Next.js/Vercel keeps `_wasm/lambda_pdf_wasm.wasm` adjacent on disk for optimal RAM usage:

```ts
import type { NextConfig } from "next";

const nextConfig: NextConfig = {
  serverExternalPackages: ["@pdfs/lambda-pdf"],
};

export default nextConfig;
```

### `app/api/invoice/route.ts`

```tsx
import { pdf } from "@pdfs/lambda-pdf";
import { renderToStaticMarkup } from "react-dom/server";

export const runtime = "nodejs";
export const dynamic = "force-dynamic";

function InvoiceTemplate({ id, total }: { id: string; total: string }) {
  return (
    <html lang="en">
      <head>
        <meta charSet="utf-8" />
        <title>{`Invoice #${id}`}</title>
        <style>{`
          body { font-family: sans-serif; color: #0f172a; margin: 0; }
          .card { background: #f8fafc; border: 1px solid #cbd5e1; border-radius: 8px; padding: 20px; }
        `}</style>
      </head>
      <body>
        <div className="card">
          <h1>Invoice #{id}</h1>
          <p>Amount due: <strong>{total}</strong></p>
        </div>
      </body>
    </html>
  );
}

export async function GET(request: Request): Promise<Response> {
  const { searchParams } = new URL(request.url);
  const id = searchParams.get("id") ?? "1042";
  const total = searchParams.get("total") ?? "$149.00";

  const html = `<!doctype html>${renderToStaticMarkup(
    <InvoiceTemplate id={id} total={total} />,
  )}`;

  const bytes = await pdf(html, {
    format: "A4",
    printBackground: true,
    margin: { top: "20mm", right: "15mm", bottom: "20mm", left: "15mm" },
    security: { allowNetwork: false, allowFileAccess: false },
  });

  return new Response(new Uint8Array(bytes), {
    status: 200,
    headers: {
      "content-type": "application/pdf",
      "content-disposition": `inline; filename="invoice-${id}.pdf"`,
      "cache-control": "no-store",
    },
  });
}
```

---

## 6. One-Prompt Puppeteer Migration (AI Coding Agent Skill)

Already have a codebase using `puppeteer`, `puppeteer-core`, `@sparticuz/chromium`, or `chrome-aws-lambda`? This repository bundles a dedicated Agent Skill at [`skills/migrate-puppeteer-to-lambda-pdf/SKILL.md`](../skills/migrate-puppeteer-to-lambda-pdf/SKILL.md) that audits `page.evaluate()` call sites, swaps dependencies, catches Node.js `Uint8Array.toString("base64")` bugs, configures `AssetSecurityOptions`, and verifies generated PDFs.

### Step 1: Install the Skill in Your Repo

```sh
# Claude Code / Cursor / Antigravity / Codex
mkdir -p .claude/skills/migrate-puppeteer-to-lambda-pdf
curl -fsSL \
  https://raw.githubusercontent.com/luisfelipeluis49/lambda-pdf/master/skills/migrate-puppeteer-to-lambda-pdf/SKILL.md \
  -o .claude/skills/migrate-puppeteer-to-lambda-pdf/SKILL.md
```

### Step 2: Run One Prompt

> *"Use the `migrate-puppeteer-to-lambda-pdf` skill to migrate this repo's PDF generation from Puppeteer to `@pdfs/lambda-pdf`."*

### What the Skill Checks Automatically

1. **Drop-in call sites:** Replaces `puppeteer-core` + `@sparticuz/chromium` with `@pdfs/lambda-pdf` (keeping `launch()` / `browser.newPage()` / `page.pdf()`, or simplifying to `pdf(html, options)`).
2. **Client-side JS audit:** Flags any `page.evaluate()`, `page.waitForSelector()`, or client-hydrated SPA templates and refactors them to server-side HTML rendering (`renderToStaticMarkup` / template strings).
3. **Node.js Base64 corruption guard:** Finds every `pdfBytes.toString("base64")` call and replaces it with `Buffer.from(pdfBytes).toString("base64")`.
4. **SSRF & diagnostics:** Configures `security: { allowedHosts: [...] }` if your app intentionally fetches internal/loopback assets, and attaches `onWarning` so missing assets never fail silently.
5. **Infra cleanup:** Removes Chromium Lambda layers, Docker `chromium` apt packages, and right-sizes Lambda memory from `1024–2048 MB` down to `256 MB`.
