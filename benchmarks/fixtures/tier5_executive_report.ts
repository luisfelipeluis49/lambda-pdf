import type { ComplexityFixture } from "../schema.ts";
import { generateBarChartPng } from "./png_gen.ts";

const CHART_LATENCY = generateBarChartPng([92, 68, 54, 41, 33, 28], 420, 160);
const CHART_COST = generateBarChartPng([100, 82, 61, 44, 29, 17], 420, 160);
const CHART_THROUGHPUT = generateBarChartPng(
  [22, 38, 55, 74, 89, 100],
  420,
  160,
);

interface ChapterDef {
  readonly id: string;
  readonly num: number;
  readonly title: string;
  readonly subtitle: string;
  readonly kpiLabel: string;
  readonly kpiValue: string;
  readonly quote: string;
  readonly chartUri?: string;
  readonly chartCaption?: string;
  readonly subsections: ReadonlyArray<
    { readonly h3: string; readonly h4: string; readonly body: string }
  >;
}

const CHAPTERS: readonly ChapterDef[] = [
  {
    id: "ch-1",
    num: 1,
    title: "Executive Summary & Serverless Mandate",
    subtitle:
      "Transitioning document pipelines from headless browsers to deterministic WebAssembly",
    kpiLabel: "Annualized Compute Reduction",
    kpiValue: "-83.6% AWS Lambda Spend",
    quote:
      "Removing a 280 MB browser binary from the critical path transforms PDF generation from a fragile memory-bound service into a predictable sub-50ms pure function.",
    chartUri: CHART_COST,
    chartCaption:
      "Figure 1.1 — Relative monthly compute cost per 1M PDFs across six migration milestones.",
    subsections: [
      {
        h3: "1.1 Operational Drivers",
        h4: "Cold-Start Elimination",
        body:
          "Serverless PDF workloads experience spiky traffic patterns at month-end billing, order dispatch, and compliance reporting windows. Headless browser containers require 1.5–3.2 seconds to unpack and initialize a Chromium binary, forcing teams to over-provision 1,769 MB to 2,048 MB Lambda instances purely for memory headroom.",
      },
      {
        h3: "1.2 Strategic Outcomes",
        h4: "Deterministic Reproducibility",
        body:
          "By embedding Open Sans, Liberation Serif, and Liberation Mono directly inside the compiled Skia Wasm module, identical HTML inputs produce byte-consistent visual output across local macOS laptops, Linux CI runners, and ARM64 Graviton Lambda functions.",
      },
    ],
  },
  {
    id: "ch-2",
    num: 2,
    title: "Architecture & Engine Internals",
    subtitle:
      "Pure Rust HTML/CSS layout paired with Skia 2D PDF vector emission",
    kpiLabel: "Self-Contained Artifact Size",
    kpiValue: "4.2 MB Gzipped ESM",
    quote:
      "All network and filesystem I/O stays cleanly at the TypeScript boundary; the Wasm core executes as a pure, sandboxed function from RenderRequest JSON to PDF bytes.",
    subsections: [
      {
        h3: "2.1 Layout & Coordinate System",
        h4: "CSS Pixel to PDF Point Mapping",
        body:
          "Skia PDF canvases operate in 72 DPI PostScript points whereas CSS layout engines compute geometry in 96 DPI CSS pixels. Applying an exact 0.75 scale transform immediately upon page creation preserves crisp fractional alignment without rounding drift across multi-page tables and grid tracks.",
      },
      {
        h3: "2.2 Security & Isolation Boundary",
        h4: "Zero-Filesystem Wasm Sandbox",
        body:
          "Compiling with -sNO_FILESYSTEM=1 eliminates ambient filesystem access inside the renderer. Malformed markup, deeply nested DOM trees exceeding 512 levels, and extreme table colspan attributes are bounded gracefully without exhausting linear memory.",
      },
    ],
  },
  {
    id: "ch-3",
    num: 3,
    title: "Cold-Start & Warm Latency Benchmarks",
    subtitle:
      "Comparative telemetry across 128 MB, 256 MB, 512 MB, and 2,048 MB profiles",
    kpiLabel: "Median Warm Render Latency",
    kpiValue: "14.2 ms (Tier 2 Invoice)",
    quote:
      "At 256 MB memory allocation, headless Chromium fails to launch due to OOM kills, while the Wasm engine completes cold start and first render in under 120 ms.",
    chartUri: CHART_LATENCY,
    chartCaption:
      "Figure 3.1 — End-to-end p95 render latency reduction across six optimization phases (ms).",
    subsections: [
      {
        h3: "3.1 Cold-Start Anatomy",
        h4: "Spawn, Instantiate, and First Render",
        body:
          "Cold-start overhead breaks down into three measurable stages: runtime process spawn, gzipped Wasm decompression plus instantiation, and first-page Skia canvas serialization. Subsequent invocations reuse the warm Wasm linear heap with zero leak slope over 1,000 iterations.",
      },
      {
        h3: "3.2 Memory Stability",
        h4: "Bounded Peak PSS",
        body:
          "Proportional Set Size (PSS) measurements confirm that peak resident memory remains below 65 MB even during 50-page stress documents, enabling dense multi-tenant concurrency inside small containers.",
      },
    ],
  },
  {
    id: "ch-4",
    num: 4,
    title: "Pagination, Outlines & PDF/UA Accessibility",
    subtitle:
      "Structural fidelity for regulatory statements, contracts, and enterprise reports",
    kpiLabel: "Structure Tree Coverage",
    kpiValue: "100% Tagged Headings & Links",
    quote:
      "Enterprise compliance teams require more than visual fidelity: generated PDFs must carry valid document outlines, semantic structure trees, and clickable internal destinations.",
    subsections: [
      {
        h3: "4.1 Table Pagination & Keep-Together Rules",
        h4: "Repeating Headers and Break Controls",
        body:
          "Long financial tables automatically repeat their thead header group at the top of each continuation page without slicing text baselines across page boundaries. Callout cards and blockquotes honor break-inside: avoid so visual groupings remain intact.",
      },
      {
        h3: "4.2 Internal Navigation & Hyperlinks",
        h4: "Named Destinations and Bookmarks",
        body:
          "Anchor links targeting fragment identifiers such as #ch-1 through #ch-6 emit native PDF GoTo annotations linked to Skia named destinations, enabling instant navigation in Adobe Acrobat, Chrome PDF Viewer, and macOS Preview.",
      },
    ],
  },
  {
    id: "ch-5",
    num: 5,
    title: "Throughput & Concurrency Scaling",
    subtitle: "Sustained multi-worker throughput under burst serverless demand",
    kpiLabel: "Sustained Single-Core Throughput",
    kpiValue: "70+ PDFs / sec",
    quote:
      "Eliminating IPC serialization over Chrome DevTools Protocol removes the primary serialization bottleneck in batch document pipelines.",
    chartUri: CHART_THROUGHPUT,
    chartCaption:
      "Figure 5.1 — Normalized pages-per-second throughput scaling across batch concurrency levels.",
    subsections: [
      {
        h3: "5.1 Burst Concurrency Behavior",
        h4: "Deterministic Output Under Parallel Load",
        body:
          "Concurrent Promise.all bursts mixing shipping labels, business invoices, resumes, and multi-page ledgers complete cleanly with identical byte lengths and zero cross-request state contamination.",
      },
      {
        h3: "5.2 Streaming Integration",
        h4: "Direct Web ReadableStream Piping",
        body:
          "Using createPDFStream(), API handlers can pipe rendered PDF chunks directly into HTTP Response bodies or object-storage uploads across Deno Deploy, AWS Lambda Function URLs, and Node.js 18+.",
      },
    ],
  },
  {
    id: "ch-6",
    num: 6,
    title: "Migration Roadmap & Governance",
    subtitle:
      "Phased adoption checklist for teams migrating off Puppeteer and Playwright",
    kpiLabel: "Average Migration Effort",
    kpiValue: "< 15 Lines Changed",
    quote:
      "Because the public API mirrors puppeteer.launch(), browser.newPage(), page.setContent(), and page.pdf(), most services migrate by swapping a single import specifier.",
    subsections: [
      {
        h3: "6.1 Drop-In Compatibility Checklist",
        h4: "Verifying Print Stylesheets",
        body:
          "Teams should audit printBackground defaults, confirm @page margins with preferCSSPageSize, and replace dynamic browser-only scripts with server-side HTML templates before cutting over production traffic.",
      },
      {
        h3: "6.2 Continuous Visual Regression",
        h4: "Automated SSIM & Text Parity Gates",
        body:
          "Integrating automated PDF inspection checks (page count, text Jaccard similarity, outline presence, and URI link verification) into CI guarantees zero regressions as templates evolve across product teams.",
      },
    ],
  },
];

const tocItemsHtml = CHAPTERS.map(
  (ch) =>
    `<li>
    <a href="#${ch.id}">Chapter ${ch.num}: ${ch.title}</a>
    <div class="toc-sub">${ch.subtitle}</div>
  </li>`,
).join("\n");

const chaptersHtml = CHAPTERS.map((ch) => {
  const subsHtml = ch.subsections.map(
    (s) =>
      `<div class="subsection">
      <h3>${s.h3}</h3>
      <h4>${s.h4}</h4>
      <p>${s.body}</p>
    </div>`,
  ).join("\n");

  const chartBlock = ch.chartUri
    ? `<div class="chart-card">
        <img class="chart-img" src="${ch.chartUri}" alt="${
      ch.chartCaption ?? "Chart"
    }" />
        <div class="chart-caption">${ch.chartCaption ?? ""}</div>
      </div>`
    : "";

  return `<section id="${ch.id}" class="chapter">
    <div class="chapter-kicker">Chapter 0${ch.num}</div>
    <h1>${ch.num}. ${ch.title}</h1>
    <h2>${ch.subtitle}</h2>

    <div class="kpi-callout">
      <div class="kpi-callout-label">${ch.kpiLabel}</div>
      <div class="kpi-callout-value">${ch.kpiValue}</div>
    </div>

    <blockquote>
      ${ch.quote}
    </blockquote>

    ${chartBlock}

    ${subsHtml}
  </section>`;
}).join("\n");

const html = `<!doctype html>
<html lang="en">
  <head>
    <meta charset="utf-8" />
    <title>2026 Serverless PDF Architecture Executive Report</title>
    <style>
      @page {
        size: A4;
        margin: 18mm 14mm;
      }
      * { box-sizing: border-box; }
      body {
        margin: 0;
        padding: 0;
        font-family: sans-serif;
        color: #1e293b;
        font-size: 11.5px;
        line-height: 1.5;
      }
      .cover-banner {
        background: linear-gradient(135deg, #0f172a, #1e3a8a, #0369a1);
        color: #ffffff;
        padding: 34px 30px;
        border-radius: 10px;
        margin-bottom: 22px;
      }
      .cover-kicker {
        font-size: 10px;
        text-transform: uppercase;
        letter-spacing: 1.8px;
        color: #7dd3fc;
        font-weight: 700;
        margin-bottom: 10px;
      }
      .cover-title {
        font-family: serif;
        font-size: 28px;
        line-height: 1.2;
        margin: 0 0 10px 0;
        color: #ffffff;
      }
      .cover-sub {
        font-size: 13px;
        color: #e2e8f0;
        margin: 0 0 16px 0;
      }
      .cover-meta {
        display: flex;
        gap: 18px;
        font-family: monospace;
        font-size: 10px;
        color: #bae6fd;
      }
      .toc-card {
        background: #f8fafc;
        border: 1px solid #cbd5e1;
        border-radius: 8px;
        padding: 18px 22px;
      }
      .toc-title {
        font-size: 14px;
        text-transform: uppercase;
        letter-spacing: 1px;
        color: #0f172a;
        margin: 0 0 12px 0;
        border-bottom: 2px solid #2563eb;
        padding-bottom: 6px;
      }
      .toc-list {
        margin: 0;
        padding-left: 18px;
      }
      .toc-list li {
        margin-bottom: 9px;
      }
      .toc-list a {
        color: #1d4ed8;
        font-weight: 700;
        text-decoration: none;
        font-size: 12px;
      }
      .toc-sub {
        font-size: 10.5px;
        color: #64748b;
        margin-top: 2px;
      }
      .chapter {
        break-before: page;
        page-break-before: always;
      }
      .chapter-kicker {
        font-size: 10px;
        font-weight: 700;
        text-transform: uppercase;
        letter-spacing: 1.5px;
        color: #0284c7;
        margin-bottom: 4px;
      }
      h1 {
        font-family: serif;
        font-size: 22px;
        color: #0f172a;
        margin: 0 0 6px 0;
        border-bottom: 2px solid #e2e8f0;
        padding-bottom: 6px;
      }
      h2 {
        font-size: 12.5px;
        font-weight: 400;
        color: #475569;
        margin: 0 0 14px 0;
      }
      h3 {
        font-size: 13.5px;
        color: #1e3a8a;
        margin: 14px 0 4px 0;
      }
      h4 {
        font-size: 11px;
        text-transform: uppercase;
        letter-spacing: 0.7px;
        color: #475569;
        margin: 4px 0 6px 0;
      }
      p {
        margin: 0 0 10px 0;
      }
      .kpi-callout {
        break-inside: avoid;
        page-break-inside: avoid;
        background: #eff6ff;
        border: 1px solid #bfdbfe;
        border-left: 5px solid #2563eb;
        border-radius: 6px;
        padding: 12px 16px;
        margin: 12px 0;
      }
      .kpi-callout-label {
        font-size: 9.5px;
        text-transform: uppercase;
        letter-spacing: 0.9px;
        color: #1e40af;
        font-weight: 700;
      }
      .kpi-callout-value {
        font-family: monospace;
        font-size: 18px;
        font-weight: 700;
        color: #0f172a;
        margin-top: 3px;
      }
      blockquote {
        break-inside: avoid;
        page-break-inside: avoid;
        margin: 12px 0;
        padding: 10px 16px;
        background: #f8fafc;
        border-left: 4px solid #0284c7;
        font-family: serif;
        font-style: italic;
        font-size: 12px;
        color: #334155;
      }
      .chart-card {
        break-inside: avoid;
        page-break-inside: avoid;
        margin: 14px 0;
        padding: 12px;
        background: #ffffff;
        border: 1px solid #cbd5e1;
        border-radius: 8px;
        display: flex;
        flex-direction: column;
        align-items: center;
        gap: 8px;
      }
      .chart-img {
        display: block;
        width: 420px;
        height: 160px;
      }
      .chart-caption {
        font-size: 10px;
        color: #475569;
        font-style: italic;
      }
      .subsection {
        margin-bottom: 10px;
      }
    </style>
  </head>
  <body>
    <div class="cover-banner">
      <div class="cover-kicker">Architecture &amp; Performance Report &bull; Q4 2026</div>
      <div class="cover-title">Serverless PDF Engineering at Cloud Scale</div>
      <div class="cover-sub">
        Deterministic HTML-to-PDF rendering with Rust, Skia, and WebAssembly across AWS Lambda, Deno, and Node.js
      </div>
      <div class="cover-meta">
        <span>DOC ID: ARCH-2026-R5</span>
        <span>DATE: 2026-12-19</span>
        <span>EDITION: FINAL</span>
      </div>
    </div>

    <div class="toc-card">
      <div class="toc-title">Table of Contents</div>
      <ol class="toc-list">
        ${tocItemsHtml}
      </ol>
    </div>

    ${chaptersHtml}
  </body>
</html>`;

export const TIER5_EXECUTIVE_REPORT: ComplexityFixture = {
  id: "tier5-executive-report",
  tier: 5,
  name: "Multi-Section Executive Report",
  category: "Long-Form / Publishing",
  description:
    "Multi-chapter executive report using @page A4 + preferCSSPageSize (overriding Letter), PDF bookmarks/outline, PDF/UA tagging, TOC with internal #ch-1..#ch-6 links, page breaks, break-inside: avoid callouts, and 3 procedural PNG bar charts.",
  html,
  pdfOptions: {
    // Deliberately set Letter to verify @page { size: A4 } + preferCSSPageSize: true overrides it
    format: "Letter",
    preferCSSPageSize: true,
    printBackground: true,
    outline: true,
    tagged: true,
  },
  expectedMinPages: 7,
  expectedMaxPages: 18,
};
