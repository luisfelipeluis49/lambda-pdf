#!/usr/bin/env -S deno run -A
/**
 * Reproducible OpenGraph & Social Preview Card Generator for `@pdfs/lambda-pdf`.
 *
 * Matches the site's warm paper & crisp white editorial design (`docs/styles.css`):
 *   - Paper `#FAF9F5`, white cards `#FFFFFF`, ink `#141413`, secondary `#57534E`
 *   - Hairlines `#E6E2D8`, vermilion accent `#C2461F`, slate `#64748B`
 *   - Typography: Newsreader (display), Inter (body/UI), IBM Plex Mono (tabular metrics)
 *
 * Pipeline (anti-blur):
 *   1. Fetches and base64-inlines Newsreader (400/500/600), Inter (400/500/600/700),
 *      and IBM Plex Mono (400/500/600) WOFF2 fonts so Chrome never has font-load races.
 *   2. Renders each HTML card in headless Google Chrome at 3x deviceScaleFactor
 *      (3600x1890 master raster).
 *   3. Downsamples with Pillow Lanczos + subtle unsharp mask to exact 1200x630
 *      RGB PNG (`optimize=True, compress_level=9`), verifying exact dimensions
 *      and enforcing the <300 KB WhatsApp thumbnail cap.
 *
 * Usage:
 *   deno run -A ./tools/generate_og_cards.ts
 */

import { join } from "node:path";

interface CardSpec {
  filename: string;
  pillText: string;
  bodyHtml: string;
  footerLeft: string;
  footerRight: string;
}

const ROOT = new URL("..", import.meta.url).pathname;
const OUT_DIR = join(ROOT, "docs", "assets");
const MAX_BYTES = 300 * 1024;
const TARGET_WIDTH = 1200;
const TARGET_HEIGHT = 630;
const DPR = 3;

const GOOGLE_FONTS_URL =
  "https://fonts.googleapis.com/css2?family=IBM+Plex+Mono:wght@400;500;600&family=Inter:wght@400;500;600;700&family=Newsreader:opsz,wght@6..72,400;6..72,500;6..72,600&display=swap";

function uint8ToBase64(bytes: Uint8Array): string {
  let binary = "";
  const chunkSize = 0x8000;
  for (let i = 0; i < bytes.length; i += chunkSize) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunkSize));
  }
  return btoa(binary);
}

async function fetchInlinedFontsCss(): Promise<string> {
  try {
    const cssResp = await fetch(GOOGLE_FONTS_URL, {
      headers: {
        "User-Agent":
          "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36",
      },
    });
    if (!cssResp.ok) throw new Error(`HTTP ${cssResp.status}`);
    const rawCss = await cssResp.text();

    const blocks = rawCss.split(/\/\*\s*([a-z-]+)\s*\*\//i);
    const selectedChunks: string[] = [];
    for (let i = 1; i < blocks.length; i += 2) {
      const subset = blocks[i].trim().toLowerCase();
      const body = blocks[i + 1] ?? "";
      if (subset === "latin" || subset === "latin-ext") {
        selectedChunks.push(body);
      }
    }
    const filteredCss = selectedChunks.length > 0
      ? selectedChunks.join("\n")
      : rawCss;

    const urlRegex = /url\((https:\/\/fonts\.gstatic\.com\/[^)]+)\)/g;
    const urls = [
      ...new Set([...filteredCss.matchAll(urlRegex)].map((m) => m[1])),
    ];

    const dataUriMap = new Map<string, string>();
    await Promise.all(
      urls.map(async (url) => {
        const fontResp = await fetch(url);
        if (!fontResp.ok) throw new Error(`Font fetch failed: ${url}`);
        const buf = new Uint8Array(await fontResp.arrayBuffer());
        dataUriMap.set(url, `data:font/woff2;base64,${uint8ToBase64(buf)}`);
      }),
    );

    const inlined = filteredCss.replace(
      urlRegex,
      (_match, url: string) => `url(${dataUriMap.get(url) ?? url})`,
    );
    console.log(
      `Inlined ${dataUriMap.size} WOFF2 font files (Newsreader + Inter + IBM Plex Mono).`,
    );
    return inlined;
  } catch (err) {
    console.warn(
      `Warning: Could not inline Google Fonts (${
        err instanceof Error ? err.message : String(err)
      }); falling back to system fonts.`,
    );
    return "";
  }
}

const BRAND_MARK_SVG =
  `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32" width="44" height="44" aria-hidden="true">
  <rect width="32" height="32" rx="7" fill="#C2461F"/>
  <path d="M11.6 8.3h3.2c1.1 0 1.8.6 2.2 1.8l4.2 12.1h1.3v1.6h-3.6l-2.6-7.8-3.4 7.8h-2.5l4.7-10.3-1.2-3.4c-.2-.5-.5-.7-1.1-.7h-1.2V8.3z" fill="#FAF9F5"/>
</svg>`;

const SHARED_CSS = `
  *, *::before, *::after {
    box-sizing: border-box;
    margin: 0;
    padding: 0;
  }

  html, body {
    width: 1200px;
    height: 630px;
    overflow: hidden;
    background: #FAF9F5;
    color: #141413;
    font-family: "Inter", system-ui, sans-serif;
    -webkit-font-smoothing: antialiased;
    text-rendering: geometricPrecision;
  }

  .card {
    width: 1200px;
    height: 630px;
    background: #FAF9F5;
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }

  .top-bar {
    width: 100%;
    height: 7px;
    background: #C2461F;
    flex: none;
  }

  .inner {
    flex: 1;
    padding: 36px 64px 32px;
    display: flex;
    flex-direction: column;
    justify-content: space-between;
  }

  .header {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }

  .brand {
    display: flex;
    align-items: center;
    gap: 14px;
  }

  .brand-name {
    font-family: "Newsreader", Georgia, serif;
    font-size: 31px;
    font-weight: 500;
    letter-spacing: -0.02em;
    line-height: 1;
    color: #141413;
  }

  .brand-scope {
    color: #78716C;
    font-weight: 400;
  }

  .pill {
    font-family: "IBM Plex Mono", ui-monospace, monospace;
    font-size: 16px;
    font-weight: 500;
    color: #9E3716;
    background: #FDF2EE;
    border: 1.5px solid #EBC6B9;
    border-radius: 999px;
    padding: 9px 22px;
    letter-spacing: -0.01em;
  }

  .hero {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }

  h1 {
    font-family: "Newsreader", Georgia, serif;
    font-size: 62px;
    font-weight: 500;
    line-height: 1.05;
    letter-spacing: -0.025em;
    color: #141413;
  }

  h1 .accent {
    color: #C2461F;
  }

  .subtitle {
    font-size: 21px;
    line-height: 1.42;
    color: #44403C;
    max-width: 1040px;
  }

  .subtitle strong {
    color: #141413;
    font-weight: 600;
  }

  .inline-code {
    font-family: "IBM Plex Mono", ui-monospace, monospace;
    font-size: 19px;
    font-weight: 500;
    color: #9E3716;
    background: #F4EFE7;
    border: 1px solid #E6E2D8;
    border-radius: 5px;
    padding: 2px 8px;
  }

  /* Crisp white editorial metric strip (mirrors website Figure 1) */
  .strip {
    background: #FFFFFF;
    border: 1px solid #E2DDD2;
    border-top: 2.5px solid #141413;
    display: grid;
    grid-template-columns: repeat(4, 1fr);
  }

  .strip-3 {
    grid-template-columns: repeat(3, 1fr);
  }

  .cell {
    padding: 22px 24px 20px;
    display: flex;
    flex-direction: column;
    justify-content: space-between;
    gap: 6px;
    border-right: 1px solid #E6E2D8;
  }

  .cell:last-child {
    border-right: none;
  }

  .kpi-val {
    font-family: "Newsreader", Georgia, serif;
    font-size: 46px;
    font-weight: 500;
    line-height: 1;
    letter-spacing: -0.025em;
    font-variant-numeric: tabular-nums;
    color: #141413;
  }

  .kpi-val.accent {
    color: #C2461F;
  }

  .kpi-label {
    font-size: 16px;
    font-weight: 600;
    color: #141413;
    margin-top: 4px;
  }

  .kpi-sub {
    font-family: "IBM Plex Mono", ui-monospace, monospace;
    font-size: 14px;
    font-weight: 500;
    color: #57534E;
    font-variant-numeric: tabular-nums;
  }

  /* Mini comparison bars inside benchmarks card */
  .mini-bars {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin-top: 4px;
  }

  .mini-bar-row {
    display: flex;
    align-items: center;
    gap: 8px;
    font-family: "IBM Plex Mono", ui-monospace, monospace;
    font-size: 13px;
    font-weight: 500;
    color: #44403C;
  }

  .mini-track {
    flex: 1;
    height: 7px;
    background: #F1EDE5;
    border-radius: 4px;
    overflow: hidden;
  }

  .mini-fill-accent {
    height: 100%;
    background: #C2461F;
    border-radius: 4px;
  }

  .mini-fill-slate {
    height: 100%;
    background: #64748B;
    border-radius: 4px;
  }

  /* Docs capability matrix card */
  .matrix-box {
    background: #FFFFFF;
    border: 1px solid #E2DDD2;
    border-top: 2.5px solid #141413;
    padding: 22px 28px;
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  .matrix-row {
    display: flex;
    align-items: center;
    gap: 14px;
  }

  .matrix-label {
    width: 122px;
    flex: none;
    font-family: "IBM Plex Mono", ui-monospace, monospace;
    font-size: 13px;
    font-weight: 600;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: #57534E;
  }

  .chips {
    display: flex;
    flex-wrap: nowrap;
    gap: 10px;
    flex: 1;
  }

  .chip {
    font-size: 15px;
    font-weight: 600;
    color: #141413;
    background: #FAF9F5;
    border: 1.5px solid #DDD8CC;
    border-radius: 6px;
    padding: 8px 15px;
    white-space: nowrap;
  }

  .chip.accent {
    color: #9E3716;
    background: #FDF2EE;
    border-color: #EBC6B9;
  }

  /* Playground split preview box */
  .play-box {
    background: #FFFFFF;
    border: 1px solid #E2DDD2;
    border-top: 2.5px solid #141413;
    display: grid;
    grid-template-columns: 0.92fr 1.08fr;
  }

  .play-code {
    padding: 20px 26px;
    border-right: 1px solid #E6E2D8;
    background: #FAF9F5;
    display: flex;
    flex-direction: column;
    justify-content: center;
    gap: 8px;
  }

  .play-code-tag {
    font-family: "IBM Plex Mono", ui-monospace, monospace;
    font-size: 12.5px;
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.08em;
    color: #78716C;
  }

  .play-code pre {
    font-family: "IBM Plex Mono", ui-monospace, monospace;
    font-size: 15.5px;
    line-height: 1.55;
    color: #141413;
  }

  .play-code .kw { color: #C2461F; font-weight: 600; }
  .play-code .str { color: #166534; }

  .play-stats {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    background: #FFFFFF;
  }

  .play-stat {
    padding: 20px 18px;
    border-right: 1px solid #E6E2D8;
    display: flex;
    flex-direction: column;
    justify-content: center;
    gap: 5px;
  }

  .play-stat:last-child {
    border-right: none;
  }

  .play-stat .kpi-val {
    font-size: 36px;
  }

  .footer {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding-top: 14px;
    border-top: 1px solid #E6E2D8;
    font-family: "IBM Plex Mono", ui-monospace, monospace;
    font-size: 15px;
    font-weight: 500;
    color: #44403C;
  }

  .footer-left strong {
    color: #141413;
    font-weight: 600;
  }

  .footer-right {
    color: #141413;
    font-weight: 500;
  }
`;

const CARDS: CardSpec[] = [
  {
    filename: "og-card.png",
    pillText: "v0.8.7 · Rust + Google Skia WebAssembly",
    bodyHtml: `
      <div class="hero">
        <h1>HTML to PDF, without shipping a browser.</h1>
        <p class="subtitle">
          Puppeteer-compatible <strong>page.pdf()</strong> in <strong>3.72 MB</strong> of Skia Wasm — passes
          <strong>128 MB AWS Lambda</strong> (92.1 MB peak PSS) and <strong>Cloudflare Workers Free Plan</strong>.
        </p>
      </div>
      <div class="strip">
        <div class="cell">
          <div class="kpi-val accent">4.7×</div>
          <div class="kpi-label">faster warm p50</div>
          <div class="kpi-sub">20.4 ms vs 96.1 ms</div>
        </div>
        <div class="cell">
          <div class="kpi-val accent">4.5×</div>
          <div class="kpi-label">more PDFs/s</div>
          <div class="kpi-sub">46.1/s vs 10.3/s</div>
        </div>
        <div class="cell">
          <div class="kpi-val">75×</div>
          <div class="kpi-label">smaller deploy</div>
          <div class="kpi-sub">3.72 MB vs 280 MB</div>
        </div>
        <div class="cell">
          <div class="kpi-val accent">91.0%</div>
          <div class="kpi-label">lower Lambda cost</div>
          <div class="kpi-sub">$0.28 vs $3.10 / 1M</div>
        </div>
      </div>
    `,
    footerLeft:
      "<strong>128 MB AWS Lambda · 2.48 MiB CF Workers</strong> · Deno · Node 18+ · Bun",
    footerRight: "luis-silva.me/lambda-pdf",
  },
  {
    filename: "og-benchmarks.png",
    pillText: "v0.8.7 Benchmark Report · vs Puppeteer",
    bodyHtml: `
      <div class="hero">
        <h1><span class="accent">v0.8.7 Benchmark Report:</span><br>@pdfs/lambda-pdf vs Puppeteer</h1>
        <p class="subtitle">
          Measured on identical HTML across <strong>6 complexity tiers</strong>, <strong>5 AWS Lambda memory tiers</strong>,
          and live <strong>Cloudflare Workers Free Plan</strong> — zero Chromium binary.
        </p>
      </div>
      <div class="strip">
        <div class="cell">
          <div class="kpi-val accent">4.7×</div>
          <div class="kpi-label">faster warm render</div>
          <div class="mini-bars">
            <div class="mini-bar-row">
              <div class="mini-track"><div class="mini-fill-accent" style="width: 21%"></div></div>
              <span>20.4ms</span>
            </div>
            <div class="mini-bar-row">
              <div class="mini-track"><div class="mini-fill-slate" style="width: 100%"></div></div>
              <span>96.1ms</span>
            </div>
          </div>
        </div>
        <div class="cell">
          <div class="kpi-val accent">91.0%</div>
          <div class="kpi-label">lower Lambda cost</div>
          <div class="kpi-sub">$0.28 vs $3.10 / 1M</div>
          <div class="kpi-sub">256 MB arm64 vs 1769 MB</div>
        </div>
        <div class="cell">
          <div class="kpi-val">6 / 6</div>
          <div class="kpi-label">tiers won warm</div>
          <div class="kpi-sub">52-page stress 2.39×</div>
          <div class="kpi-sub">1.000 text Jaccard</div>
        </div>
        <div class="cell">
          <div class="kpi-val">128 MB</div>
          <div class="kpi-label">AWS Lambda PASS</div>
          <div class="kpi-sub">92.1 MB PSS (35.9 free)</div>
          <div class="kpi-sub">Chromium OOM @ 173.7 MB</div>
        </div>
      </div>
    `,
    footerLeft:
      "<strong>AWS · GCP · Azure · CF Workers 2.48 MiB</strong> live edge verified",
    footerRight: "luis-silva.me/lambda-pdf/benchmarks.html",
  },
  {
    filename: "og-docs.png",
    pillText: "v0.8.7 · API & Deployment Docs",
    bodyHtml: `
      <div class="hero">
        <h1>@pdfs/lambda-pdf v0.8.7<br>Documentation</h1>
        <p class="subtitle">
          Drop-in Puppeteer <span class="inline-code">page.pdf()</span> in <strong>3.72 MB of Rust + Skia WebAssembly</strong>
          — API reference, serverless cloud guides, and enterprise PDF compliance.
        </p>
      </div>
      <div class="matrix-box">
        <div class="matrix-row">
          <div class="matrix-label">Serverless</div>
          <div class="chips">
            <span class="chip accent">AWS Lambda 128 MB</span>
            <span class="chip">GCP Cloud Functions</span>
            <span class="chip">Azure Functions</span>
            <span class="chip accent">CF Workers 2.48 MiB</span>
          </div>
        </div>
        <div class="matrix-row">
          <div class="matrix-label">Enterprise</div>
          <div class="chips">
            <span class="chip">Tailwind CSS v3/v4</span>
            <span class="chip">PDF/A-3b &amp; PDF/UA-1</span>
            <span class="chip">AES-256 &amp; PAdES</span>
            <span class="chip">HarfBuzz RTL/CJK &amp; SVG</span>
          </div>
        </div>
      </div>
    `,
    footerLeft:
      "<strong>18 PDFOptions</strong> · Zero Chromium · Deno · Node 18+ · Bun · llms.txt",
    footerRight: "luis-silva.me/lambda-pdf/docs.html",
  },
  {
    filename: "og-playground.png",
    pillText: "Live Playground · 100% Client-Side Wasm",
    bodyHtml: `
      <div class="hero">
        <h1>Try <span class="accent">@pdfs/lambda-pdf</span><br>directly in your browser.</h1>
        <p class="subtitle">
          Edit HTML &amp; CSS, toggle Puppeteer <span class="inline-code">PDFOptions</span>, and render real vector PDFs
          in <strong>~15 ms</strong> with zero backend server calls.
        </p>
      </div>
      <div class="play-box">
        <div class="play-code">
          <div class="play-code-tag">In-browser Skia WebAssembly</div>
          <pre><span class="kw">const</span> pdf = <span class="kw">await</span> page.pdf({
  format: <span class="str">"A4"</span>,
  printBackground: <span class="kw">true</span>,
  pdfA: <span class="str">"3b"</span>,
});</pre>
        </div>
        <div class="play-stats">
          <div class="play-stat">
            <div class="kpi-val accent">14 ms</div>
            <div class="kpi-label">warm invoice</div>
            <div class="kpi-sub">in-browser Wasm</div>
          </div>
          <div class="play-stat">
            <div class="kpi-val">0</div>
            <div class="kpi-label">server calls</div>
            <div class="kpi-sub">100% private</div>
          </div>
          <div class="play-stat">
            <div class="kpi-val">6</div>
            <div class="kpi-label">live presets</div>
            <div class="kpi-sub">Invoice · RTL · SVG</div>
          </div>
        </div>
      </div>
    `,
    footerLeft:
      "<strong>Paste HTML · Edit CSS · Download Real PDFs</strong> · Zero Chromium",
    footerRight: "luis-silva.me/lambda-pdf/playground.html",
  },
];

function buildHtml(spec: CardSpec, fontsCss: string): string {
  return `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<style>
${fontsCss}
${SHARED_CSS}
</style>
</head>
<body>
  <div class="card">
    <div class="top-bar"></div>
    <div class="inner">
      <header class="header">
        <div class="brand">
          ${BRAND_MARK_SVG}
          <div class="brand-name"><span class="brand-scope">@pdfs/</span>lambda-pdf</div>
        </div>
        <div class="pill">${spec.pillText}</div>
      </header>
      ${spec.bodyHtml}
      <footer class="footer">
        <span class="footer-left">${spec.footerLeft}</span>
        <span class="footer-right">${spec.footerRight}</span>
      </footer>
    </div>
  </div>
</body>
</html>`;
}

async function runCmd(cmd: string, args: string[]): Promise<void> {
  const proc = new Deno.Command(cmd, {
    args,
    stdout: "piped",
    stderr: "piped",
  });
  const out = await proc.output();
  if (!out.success) {
    const stderr = new TextDecoder().decode(out.stderr);
    throw new Error(`Command failed (${cmd}): ${stderr}`);
  }
}

async function findChrome(): Promise<string> {
  for (const bin of ["google-chrome", "chromium", "chromium-browser"]) {
    try {
      const out = await new Deno.Command("which", { args: [bin] }).output();
      if (out.success) {
        return new TextDecoder().decode(out.stdout).trim();
      }
    } catch {
      // ignore
    }
  }
  throw new Error(
    "No Chrome/Chromium binary found in PATH (tried google-chrome, chromium, chromium-browser).",
  );
}

async function main(): Promise<void> {
  await Deno.mkdir(OUT_DIR, { recursive: true });
  const chromeBin = await findChrome();
  const fontsCss = await fetchInlinedFontsCss();
  const tmpDir = await Deno.makeTempDir({ prefix: "lambda_pdf_og_" });

  try {
    const pairs: Array<{ raw: string; final: string; filename: string }> = [];

    for (const spec of CARDS) {
      const htmlPath = join(tmpDir, `${spec.filename}.html`);
      const rawPng = join(tmpDir, `${spec.filename}.3x.png`);
      const finalPng = join(OUT_DIR, spec.filename);

      await Deno.writeTextFile(htmlPath, buildHtml(spec, fontsCss));
      await runCmd(chromeBin, [
        "--headless=new",
        "--disable-gpu",
        "--no-sandbox",
        "--hide-scrollbars",
        "--disable-dev-shm-usage",
        `--force-device-scale-factor=${DPR}`,
        `--window-size=${TARGET_WIDTH},${TARGET_HEIGHT}`,
        "--virtual-time-budget=2000",
        `--screenshot=${rawPng}`,
        `file://${htmlPath}`,
      ]);
      pairs.push({ raw: rawPng, final: finalPng, filename: spec.filename });
    }

    const pyScript = `
import json, sys
from PIL import Image, ImageFilter

pairs = json.loads(sys.argv[1])
tw, th = ${TARGET_WIDTH}, ${TARGET_HEIGHT}

for item in pairs:
    im = Image.open(item["raw"]).convert("RGB")
    if im.size != (tw * ${DPR}, th * ${DPR}):
        raise SystemExit(f"Unexpected raw size for {item['filename']}: {im.size}")
    out = im.resize((tw, th), Image.Resampling.LANCZOS)
    out = out.filter(ImageFilter.UnsharpMask(radius=0.5, percent=30, threshold=3))
    out.save(item["final"], format="PNG", optimize=True, compress_level=9)
`;
    await runCmd("python3", ["-c", pyScript, JSON.stringify(pairs)]);

    console.log("\nGenerated paper/white editorial OpenGraph cards:");
    let failed = false;
    for (const p of pairs) {
      const stat = await Deno.stat(p.final);
      const kb = (stat.size / 1024).toFixed(1);
      const ok = stat.size <= MAX_BYTES;
      if (!ok) failed = true;
      console.log(
        `  ${ok ? "✓" : "✗"} docs/assets/${
          p.filename.padEnd(20)
        } ${TARGET_WIDTH}×${TARGET_HEIGHT}  ${kb} KB`,
      );
    }
    if (failed) {
      throw new Error(
        `One or more OG cards exceeded the ${MAX_BYTES} byte cap.`,
      );
    }
  } finally {
    await Deno.remove(tmpDir, { recursive: true });
  }
}

if (import.meta.main) {
  await main();
}
