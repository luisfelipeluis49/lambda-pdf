#!/usr/bin/env -S deno run -A
/**
 * Reproducible OpenGraph & Social Preview Card Generator for `@pdfs/lambda-pdf`.
 *
 * Generates four crisp, publication-grade 1200x630 PNG cards:
 *   - docs/assets/og-card.png         (Home / GitHub Social Preview)
 *   - docs/assets/og-benchmarks.png   (Benchmark Report vs Puppeteer)
 *   - docs/assets/og-docs.png         (Documentation & Cloud Guides)
 *   - docs/assets/og-playground.png   (Live In-Browser PDF Playground)
 *
 * Pipeline (anti-blur):
 *   1. Fetches and base64-inlines Inter (500/600/700/800) & IBM Plex Mono
 *      (500/600/700) WOFF2 fonts so Chrome never suffers font-load races.
 *      Falls back cleanly to local Fira Sans / Fira Mono if offline.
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
  pillLive?: boolean;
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
  "https://fonts.googleapis.com/css2?family=IBM+Plex+Mono:wght@500;600;700&family=Inter:wght@500;600;700;800&display=swap";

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
        // Modern Chrome UA ensures Google Fonts returns compact WOFF2 subsets
        "User-Agent":
          "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36",
      },
    });
    if (!cssResp.ok) {
      throw new Error(`HTTP ${cssResp.status}`);
    }
    const rawCss = await cssResp.text();

    // Keep only the `latin` and `latin-ext` unicode blocks to avoid downloading
    // Cyrillic/Greek/Vietnamese subsets we don't render.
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
      `Inlined ${dataUriMap.size} WOFF2 font files (Inter + IBM Plex Mono).`,
    );
    return inlined;
  } catch (err) {
    console.warn(
      `Warning: Could not inline Google Fonts (${
        err instanceof Error ? err.message : String(err)
      }); falling back to system Fira Sans / Fira Mono.`,
    );
    return "";
  }
}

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
    background: #0d0e11;
    color: #faf9f5;
    font-family: "Inter", "Fira Sans", "Ubuntu Sans", system-ui, sans-serif;
    -webkit-font-smoothing: antialiased;
    text-rendering: geometricPrecision;
  }

  .card {
    position: relative;
    width: 1200px;
    height: 630px;
    background: #0d0e11;
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }

  /* Subtle architectural grid lines (compresses cleanly in lossless 24-bit PNG) */
  .card::before {
    content: "";
    position: absolute;
    inset: 0;
    background-image:
      linear-gradient(to right, rgba(255, 255, 255, 0.032) 1px, transparent 1px),
      linear-gradient(to bottom, rgba(255, 255, 255, 0.032) 1px, transparent 1px);
    background-size: 48px 48px;
    pointer-events: none;
  }

  /* Signature vermilion top accent stripe */
  .top-bar {
    position: relative;
    z-index: 2;
    height: 8px;
    width: 100%;
    background: #e85526;
    flex-shrink: 0;
  }

  .inner {
    position: relative;
    z-index: 2;
    flex: 1;
    padding: 36px 54px 32px;
    display: flex;
    flex-direction: column;
    justify-content: space-between;
  }

  /* Header */
  .header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 20px;
  }

  .brand {
    display: flex;
    align-items: center;
    gap: 16px;
  }

  .brand-mark {
    width: 48px;
    height: 48px;
    border-radius: 12px;
    background: #dc4c1f;
    border: 2px solid #ff7a50;
    display: flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
  }

  .brand-name {
    font-size: 28px;
    line-height: 1;
    letter-spacing: -0.025em;
  }

  .brand-scope {
    color: #9ea4b0;
    font-weight: 600;
  }

  .brand-pkg {
    color: #ffffff;
    font-weight: 800;
  }

  .pill {
    display: inline-flex;
    align-items: center;
    gap: 10px;
    padding: 9px 20px;
    border-radius: 999px;
    border: 2px solid rgba(255, 107, 61, 0.55);
    background: rgba(232, 85, 38, 0.14);
    font-family: "IBM Plex Mono", "Fira Mono", monospace;
    font-size: 18px;
    font-weight: 700;
    letter-spacing: 0.02em;
    color: #ff8e6b;
    white-space: nowrap;
  }

  .pill-live {
    border-color: rgba(52, 211, 153, 0.6);
    background: rgba(16, 185, 129, 0.14);
    color: #5eead4;
  }

  .live-dot {
    width: 11px;
    height: 11px;
    border-radius: 999px;
    background: #34d399;
    box-shadow: 0 0 0 4px rgba(52, 211, 153, 0.28);
  }

  /* Typography */
  .mono {
    font-family: "IBM Plex Mono", "Fira Mono", monospace;
  }

  .accent {
    color: #ff6b3d;
  }

  .emerald {
    color: #34d399;
  }

  .white {
    color: #ffffff;
  }

  .hero-split {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 32px;
  }

  .hero-copy {
    flex: 1;
    min-width: 0;
  }

  h1 {
    font-size: 62px;
    font-weight: 800;
    line-height: 1.05;
    letter-spacing: -0.038em;
    color: #ffffff;
  }

  .subtitle {
    margin-top: 16px;
    font-size: 22px;
    font-weight: 500;
    line-height: 1.38;
    color: #d4d7df;
  }

  .subtitle strong {
    color: #ffffff;
    font-weight: 700;
  }

  .inline-code {
    font-family: "IBM Plex Mono", "Fira Mono", monospace;
    font-weight: 700;
    color: #ff8e6b;
    background: rgba(232, 85, 38, 0.16);
    border: 2px solid rgba(255, 107, 61, 0.42);
    border-radius: 8px;
    padding: 1px 10px;
    font-size: 21px;
  }

  /* Right visual panel */
  .panel {
    background: #151820;
    border: 2px solid #2e3442;
    border-radius: 16px;
    padding: 20px 24px;
    flex-shrink: 0;
  }

  .panel-title {
    font-family: "IBM Plex Mono", "Fira Mono", monospace;
    font-size: 18px;
    font-weight: 700;
    letter-spacing: 0.03em;
    color: #b4bac6;
    margin-bottom: 14px;
  }

  /* Comparison bars */
  .bar-group {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }

  .bar-row {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .bar-meta {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 12px;
  }

  .bar-name {
    font-size: 19px;
    font-weight: 700;
    color: #f4f5f7;
  }

  .bar-name.muted {
    color: #b4bac6;
    font-weight: 600;
  }

  .bar-val {
    font-family: "IBM Plex Mono", "Fira Mono", monospace;
    font-size: 20px;
    font-weight: 700;
    font-variant-numeric: tabular-nums;
  }

  .bar-track {
    width: 100%;
    height: 16px;
    border-radius: 8px;
    background: #232731;
    overflow: hidden;
  }

  .bar-fill-accent {
    height: 100%;
    border-radius: 8px;
    background: linear-gradient(90deg, #e04f22 0%, #ff7347 100%);
  }

  .bar-fill-slate {
    height: 100%;
    border-radius: 8px;
    background: #64748b;
  }

  /* 4-up KPI Grid */
  .kpi-grid {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 16px;
  }

  .kpi-grid-3 {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 18px;
  }

  .kpi {
    background: #151820;
    border: 2px solid #2e3442;
    border-radius: 14px;
    padding: 18px 20px;
    display: flex;
    flex-direction: column;
    gap: 5px;
  }

  .kpi-highlight {
    border-color: rgba(255, 107, 61, 0.58);
    background: #1c1616;
  }

  .kpi-pass {
    border-color: rgba(52, 211, 153, 0.52);
    background: #121c1a;
  }

  .kpi-num {
    font-size: 48px;
    font-weight: 800;
    line-height: 1.04;
    letter-spacing: -0.03em;
    font-variant-numeric: tabular-nums;
  }

  .kpi-label {
    font-size: 20px;
    font-weight: 700;
    color: #f4f5f7;
    margin-top: 2px;
  }

  .kpi-sub {
    font-family: "IBM Plex Mono", "Fira Mono", monospace;
    font-size: 18px;
    font-weight: 600;
    color: #b4bac6;
    font-variant-numeric: tabular-nums;
  }

  /* Docs Feature Tiles (4x2) */
  .tile-grid {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 14px;
  }

  .tile {
    background: #151820;
    border: 2px solid #2e3442;
    border-radius: 12px;
    padding: 15px 14px;
    display: flex;
    align-items: center;
    gap: 10px;
    font-size: 18.5px;
    font-weight: 700;
    color: #f4f5f7;
    white-space: nowrap;
  }

  .tile-accent {
    border-color: rgba(255, 107, 61, 0.58);
    background: #1c1616;
  }

  .tile-dot {
    width: 10px;
    height: 10px;
    border-radius: 999px;
    background: #ff6b3d;
    flex-shrink: 0;
  }

  .tile-dot.emerald-dot {
    background: #34d399;
  }

  /* Code card (Docs) */
  .code-panel {
    width: 552px;
    padding: 0;
    overflow: hidden;
  }

  .code-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 12px 18px;
    background: #1d2028;
    border-bottom: 2px solid #2e3442;
  }

  .dots {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .dot {
    width: 12px;
    height: 12px;
    border-radius: 999px;
  }

  .dot-r { background: #ef4444; }
  .dot-y { background: #f59e0b; }
  .dot-g { background: #22c55e; }

  .code-file {
    font-family: "IBM Plex Mono", "Fira Mono", monospace;
    font-size: 18px;
    font-weight: 600;
    color: #b4bac6;
  }

  .code-body {
    padding: 20px 22px;
    font-family: "IBM Plex Mono", "Fira Mono", monospace;
    font-size: 18px;
    font-weight: 600;
    line-height: 1.65;
    color: #f4f5f7;
    white-space: pre;
  }

  .tok-kw { color: #ff8e6b; }
  .tok-str { color: #6ee7b7; }
  .tok-fn { color: #93c5fd; }
  .tok-dim { color: #9ea4b0; }

  /* Playground Mockup */
  .pg-panel {
    width: 492px;
    padding: 0;
    overflow: hidden;
  }

  .pg-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 11px 18px;
    background: #1d2028;
    border-bottom: 2px solid #2b303b;
  }

  .pg-badge {
    font-family: "IBM Plex Mono", "Fira Mono", monospace;
    font-size: 18px;
    font-weight: 700;
    color: #34d399;
    background: rgba(16, 185, 129, 0.16);
    border: 2px solid rgba(52, 211, 153, 0.45);
    border-radius: 8px;
    padding: 2px 10px;
  }

  .pg-split {
    display: grid;
    grid-template-columns: 1.08fr 0.92fr;
    align-items: stretch;
    position: relative;
  }

  .pg-editor {
    padding: 18px 20px;
    border-right: 2px solid #2e3442;
    font-family: "IBM Plex Mono", "Fira Mono", monospace;
    font-size: 18px;
    font-weight: 600;
    line-height: 1.55;
    color: #e4e7ee;
    background: #12141a;
    display: flex;
    flex-direction: column;
    justify-content: center;
    white-space: pre;
  }

  .pg-preview {
    padding: 16px 18px;
    background: #1c1f27;
    display: flex;
    align-items: center;
    justify-content: center;
  }

  .pdf-sheet {
    width: 100%;
    background: #ffffff;
    border-radius: 8px;
    overflow: hidden;
    color: #141413;
  }

  .pdf-stripe {
    height: 7px;
    background: #d94e22;
  }

  .pdf-content {
    padding: 12px 14px 14px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .pdf-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }

  .pdf-title {
    font-size: 18px;
    font-weight: 800;
    color: #141413;
    letter-spacing: -0.02em;
  }

  .pdf-tag {
    font-family: "IBM Plex Mono", "Fira Mono", monospace;
    font-size: 15px;
    font-weight: 700;
    color: #ffffff;
    background: #c9441a;
    border-radius: 5px;
    padding: 2px 7px;
  }

  .pdf-lines {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin: 2px 0;
  }

  .pdf-line {
    height: 7px;
    border-radius: 4px;
    background: #cbd5e1;
  }

  .pdf-total {
    margin-top: 2px;
    padding-top: 8px;
    border-top: 2px solid #e2e8f0;
    display: flex;
    align-items: center;
    justify-content: space-between;
    font-family: "IBM Plex Mono", "Fira Mono", monospace;
    font-size: 18px;
    font-weight: 700;
    color: #c9441a;
  }

  .pg-arrow {
    position: absolute;
    left: 54%;
    top: 50%;
    transform: translate(-50%, -50%);
    width: 34px;
    height: 34px;
    border-radius: 999px;
    background: #e04f22;
    border: 3px solid #0d0e11;
    color: #ffffff;
    font-size: 19px;
    font-weight: 800;
    display: flex;
    align-items: center;
    justify-content: center;
  }

  /* Benchmark pass callout row inside right panel */
  .bench-status {
    margin-top: 14px;
    padding-top: 12px;
    border-top: 2px solid #2b303b;
    display: flex;
    align-items: center;
    justify-content: space-between;
    font-family: "IBM Plex Mono", "Fira Mono", monospace;
    font-size: 18px;
    font-weight: 700;
  }

  /* Footer */
  .footer {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 20px;
    padding-top: 14px;
    border-top: 2px solid #242832;
    font-family: "IBM Plex Mono", "Fira Mono", monospace;
    font-size: 19px;
    font-weight: 600;
  }

  .footer-left {
    color: #cfd3dc;
  }

  .footer-right {
    color: #ff8e6b;
    font-weight: 700;
  }
`;

const BRAND_MARK_SVG = `
<svg width="28" height="28" viewBox="0 0 32 32" fill="none" xmlns="http://www.w3.org/2000/svg" aria-hidden="true">
  <path d="M8.5 5.5H13.4L23.5 26.5H18.4L14.5 18.1L10.3 26.5H5.5L12.1 13.7L10.2 9.5H8.5V5.5Z" fill="#FFFFFF"/>
</svg>
`.trim();

const CARDS: CardSpec[] = [
  {
    filename: "og-card.png",
    pillText: "v0.8.7 · RUST + SKIA WASM",
    bodyHtml: `
      <div class="hero-split">
        <div class="hero-copy">
          <h1>HTML to PDF<br>without <span class="accent">Chromium.</span></h1>
          <p class="subtitle">
            Drop-in Puppeteer <span class="inline-code">page.pdf()</span> in <strong>3.72 MB</strong> of Skia Wasm.
          </p>
        </div>
        <div class="panel" style="width: 416px;">
          <div class="panel-title">WARM P50 RENDER</div>
          <div class="bar-group">
            <div class="bar-row">
              <div class="bar-meta">
                <span class="bar-name">lambda-pdf</span>
                <span class="bar-val accent">20.4 ms</span>
              </div>
              <div class="bar-track">
                <div class="bar-fill-accent" style="width: 21.2%;"></div>
              </div>
            </div>
            <div class="bar-row">
              <div class="bar-meta">
                <span class="bar-name muted">Puppeteer</span>
                <span class="bar-val" style="color: #cbd5e1;">96.1 ms</span>
              </div>
              <div class="bar-track">
                <div class="bar-fill-slate" style="width: 100%;"></div>
              </div>
            </div>
          </div>
        </div>
      </div>

      <div class="kpi-grid">
        <div class="kpi kpi-highlight">
          <div class="kpi-num accent">4.7×</div>
          <div class="kpi-label">Faster warm p50</div>
          <div class="kpi-sub">20.4 vs 96.1 ms</div>
        </div>
        <div class="kpi">
          <div class="kpi-num white">75×</div>
          <div class="kpi-label">Smaller deploy</div>
          <div class="kpi-sub">3.72 vs 280 MB</div>
        </div>
        <div class="kpi kpi-highlight">
          <div class="kpi-num accent">91%</div>
          <div class="kpi-label">Cheaper Lambda</div>
          <div class="kpi-sub">$0.28 vs $3.10/1M</div>
        </div>
        <div class="kpi kpi-pass">
          <div class="kpi-num emerald">128 MB</div>
          <div class="kpi-label">Lambda &amp; Edge</div>
          <div class="kpi-sub">2.44 MiB Workers</div>
        </div>
      </div>
    `,
    footerLeft: "128 MB AWS Lambda · 2.44 MiB CF Workers · Deno · Node · Bun",
    footerRight: "jsr.io/@pdfs/lambda-pdf",
  },
  {
    filename: "og-benchmarks.png",
    pillText: "v0.8.7 · BENCHMARK REPORT",
    bodyHtml: `
      <div class="hero-split">
        <div class="hero-copy">
          <h1><span class="accent">Benchmark</span><br>vs Puppeteer.</h1>
          <p class="subtitle">
            Identical HTML across <strong>6 tiers</strong>, <strong>5 Lambda sizes</strong> &amp; <strong>workerd</strong>.
          </p>
        </div>
        <div class="panel" style="width: 452px;">
          <div class="panel-title">WARM P50 LATENCY · LOWER IS FASTER</div>
          <div class="bar-group">
            <div class="bar-row">
              <div class="bar-meta">
                <span class="bar-name">lambda-pdf</span>
                <span class="bar-val accent">20.4 ms (4.7×)</span>
              </div>
              <div class="bar-track">
                <div class="bar-fill-accent" style="width: 21.2%;"></div>
              </div>
            </div>
            <div class="bar-row">
              <div class="bar-meta">
                <span class="bar-name muted">Puppeteer</span>
                <span class="bar-val" style="color: #cbd5e1;">96.1 ms</span>
              </div>
              <div class="bar-track">
                <div class="bar-fill-slate" style="width: 100%;"></div>
              </div>
            </div>
          </div>
          <div class="bench-status">
            <span class="emerald">128 MB PASS · 92.1 MB</span>
            <span style="color: #f87171;">Chrome OOM</span>
          </div>
        </div>
      </div>

      <div class="kpi-grid">
        <div class="kpi">
          <div class="kpi-num white">6 / 6</div>
          <div class="kpi-label">Tiers won warm</div>
          <div class="kpi-sub">1.000 text match</div>
        </div>
        <div class="kpi kpi-highlight">
          <div class="kpi-num accent">4.7×</div>
          <div class="kpi-label">Faster warm p50</div>
          <div class="kpi-sub">46.1 vs 10.3/s</div>
        </div>
        <div class="kpi kpi-highlight">
          <div class="kpi-num accent">91%</div>
          <div class="kpi-label">Cheaper Lambda</div>
          <div class="kpi-sub">$0.28 vs $3.10/1M</div>
        </div>
        <div class="kpi kpi-pass">
          <div class="kpi-num emerald">128 MB</div>
          <div class="kpi-label">Lambda PASS</div>
          <div class="kpi-sub">92.1 MB peak PSS</div>
        </div>
      </div>
    `,
    footerLeft: "AWS · GCP · Azure · CF Workers 2.44 MiB wasm-lite",
    footerRight: "luis-silva.me/lambda-pdf/benchmarks",
  },
  {
    filename: "og-docs.png",
    pillText: "v0.8.7 · API & CLOUD DOCS",
    bodyHtml: `
      <div class="hero-split">
        <div class="hero-copy">
          <h1>Drop-in<br><span class="accent mono" style="font-size: 56px; letter-spacing: -0.04em;">page.pdf()</span> API.</h1>
          <p class="subtitle">
            Puppeteer-compatible API, serverless cloud guides &amp; enterprise PDF specs.
          </p>
        </div>
        <div class="panel code-panel">
          <div class="code-bar">
            <div class="dots">
              <span class="dot dot-r"></span>
              <span class="dot dot-y"></span>
              <span class="dot dot-g"></span>
            </div>
            <span class="code-file">render.ts · 3.72 MB Wasm</span>
          </div>
          <div class="code-body"><span class="tok-kw">import</span> puppeteer <span class="tok-kw">from</span> <span class="tok-str">"@pdfs/lambda-pdf"</span>;
<span class="tok-kw">await</span> page.<span class="tok-fn">setContent</span>(html);
<span class="tok-kw">const</span> pdf = <span class="tok-kw">await</span> page.<span class="tok-fn">pdf</span>({ format: <span class="tok-str">"A4"</span> });</div>
        </div>
      </div>

      <div class="tile-grid">
        <div class="tile tile-accent"><span class="tile-dot"></span>AWS Lambda 128 MB</div>
        <div class="tile"><span class="tile-dot"></span>GCP Functions</div>
        <div class="tile"><span class="tile-dot"></span>Azure Functions</div>
        <div class="tile tile-accent"><span class="tile-dot"></span>CF Workers 2.44 MiB</div>
        <div class="tile"><span class="tile-dot emerald-dot"></span>Tailwind CSS v4</div>
        <div class="tile"><span class="tile-dot emerald-dot"></span>PDF/A-3b ZUGFeRD</div>
        <div class="tile"><span class="tile-dot emerald-dot"></span>HarfBuzz RTL/CJK</div>
        <div class="tile"><span class="tile-dot emerald-dot"></span>AES-256 &amp; PAdES</div>
      </div>
    `,
    footerLeft: "18 PDFOptions · Zero Chromium · Deno · Node · Bun · llms.txt",
    footerRight: "luis-silva.me/lambda-pdf/docs",
  },
  {
    filename: "og-playground.png",
    pillText: "LIVE · 100% IN-BROWSER WASM",
    pillLive: true,
    bodyHtml: `
      <div class="hero-split">
        <div class="hero-copy">
          <h1>Live In-Browser<br><span class="accent">PDF Playground.</span></h1>
          <p class="subtitle">
            Paste HTML &amp; render real PDFs in <strong>~20 ms</strong> — 100% client-side in Skia Wasm.
          </p>
        </div>
        <div class="panel pg-panel">
          <div class="pg-bar">
            <div class="dots">
              <span class="dot dot-r"></span>
              <span class="dot dot-y"></span>
              <span class="dot dot-g"></span>
            </div>
            <span class="code-file">HTML → PDF</span>
            <span class="pg-badge">19.8 ms</span>
          </div>
          <div class="pg-split">
            <div class="pg-editor"><div><span class="tok-kw">&lt;h1&gt;</span>Invoice<span class="tok-kw">&lt;/h1&gt;</span></div><div><span class="tok-kw">&lt;p&gt;</span>Skia Wasm<span class="tok-kw">&lt;/p&gt;</span></div><div><span class="tok-kw">&lt;b&gt;</span><span class="tok-str">$4,200.00</span><span class="tok-kw">&lt;/b&gt;</span></div></div>
            <div class="pg-preview">
              <div class="pdf-sheet">
                <div class="pdf-stripe"></div>
                <div class="pdf-content">
                  <div class="pdf-head">
                    <span class="pdf-title">Invoice</span>
                    <span class="pdf-tag">PDF</span>
                  </div>
                  <div class="pdf-lines">
                    <div class="pdf-line" style="width: 88%;"></div>
                    <div class="pdf-line" style="width: 64%;"></div>
                  </div>
                  <div class="pdf-total">
                    <span>TOTAL</span>
                    <span>$4,200</span>
                  </div>
                </div>
              </div>
            </div>
            <div class="pg-arrow">→</div>
          </div>
        </div>
      </div>

      <div class="kpi-grid-3">
        <div class="kpi kpi-highlight">
          <div class="kpi-num accent">~20 ms</div>
          <div class="kpi-label">Instant Skia render</div>
          <div class="kpi-sub">Runs in your browser tab</div>
        </div>
        <div class="kpi kpi-pass">
          <div class="kpi-num emerald">0 calls</div>
          <div class="kpi-label">Zero backend server</div>
          <div class="kpi-sub">100% private client Wasm</div>
        </div>
        <div class="kpi">
          <div class="kpi-num white">Real PDF</div>
          <div class="kpi-label">Download &amp; inspect</div>
          <div class="kpi-sub">Vectors, fonts &amp; CSS Grid</div>
        </div>
      </div>
    `,
    footerLeft: "Paste HTML · Edit CSS · Download Real Vector PDFs",
    footerRight: "luis-silva.me/lambda-pdf/playground",
  },
];

function buildHtml(spec: CardSpec, fontsCss: string): string {
  const pillClass = spec.pillLive ? "pill pill-live" : "pill";
  const liveDot = spec.pillLive ? '<span class="live-dot"></span>' : "";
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
          <div class="brand-mark">${BRAND_MARK_SVG}</div>
          <div class="brand-name"><span class="brand-scope">@pdfs/</span><span class="brand-pkg">lambda-pdf</span></div>
        </div>
        <div class="${pillClass}">${liveDot}${spec.pillText}</div>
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

    // High-quality 3x -> 1x Lanczos downsample + subtle crisp unsharp mask + PNG optimization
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
    # Subtle micro-sharpen after 3x supersampling for razor-sharp stems without ringing
    out = out.filter(ImageFilter.UnsharpMask(radius=0.5, percent=35, threshold=3))
    out.save(item["final"], format="PNG", optimize=True, compress_level=9)
`;
    await runCmd("python3", ["-c", pyScript, JSON.stringify(pairs)]);

    console.log("\nGenerated OpenGraph cards:");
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
