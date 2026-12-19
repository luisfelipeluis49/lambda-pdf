import type { ComplexityFixture } from "../schema.ts";

function buildMegaDocHtml(): string {
  const sections: string[] = [];
  for (let i = 1; i <= 260; i++) {
    const idStr = String(i).padStart(3, "0");
    const region = ["us-east-1", "us-west-2", "eu-central-1", "ap-northeast-1"][
      (i - 1) % 4
    ];
    const latency = 12 + ((i * 19) % 48);
    const pssMb = 34 + ((i * 7) % 24);
    const includeMiniTable = i % 2 === 0;

    const tableHtml = includeMiniTable
      ? `<table>
          <thead>
            <tr>
              <th>Metric</th>
              <th class="num">Baseline</th>
              <th class="num">Measured</th>
              <th class="num">Delta</th>
            </tr>
          </thead>
          <tbody>
            <tr>
              <td>Cold Start (ms)</td>
              <td class="num">1840.0</td>
              <td class="num">${(latency * 4.5).toFixed(1)}</td>
              <td class="num">-93.2%</td>
            </tr>
            <tr>
              <td>Warm p95 (ms)</td>
              <td class="num">142.0</td>
              <td class="num">${latency.toFixed(1)}</td>
              <td class="num">-81.5%</td>
            </tr>
          </tbody>
        </table>`
      : "";

    sections.push(`<div class="record-card">
      <div class="record-head">
        <span class="record-title">STRESS_RECORD_${idStr} &mdash; Cluster Telemetry Snapshot</span>
        <span class="record-badge">${region}</span>
      </div>
      <p>
        Deterministic stress benchmark entry #${idStr} evaluating sustained pagination,
        text shaping, border painting, and layout throughput across multi-page PDF streams.
        Measured warm execution time was <strong>${latency} ms</strong> with peak resident
        memory of <strong>${pssMb} MB</strong> inside a 256 MB serverless execution slice.
      </p>
      <p class="record-meta">
        Audit checksum: <code>sha256:${idStr}a9f4c2e8b10d</code> &bull;
        Worker pool: <code>${region}-arm64</code> &bull;
        Status: <strong>VERIFIED</strong>
      </p>
      ${tableHtml}
    </div>`);
  }

  return `<!doctype html>
<html lang="en">
  <head>
    <meta charset="utf-8" />
    <title>Tier 6 Stress Mega-Document (260 Records)</title>
    <style>
      * { box-sizing: border-box; }
      body {
        margin: 0;
        padding: 0;
        font-family: sans-serif;
        color: #0f172a;
        font-size: 11px;
        line-height: 1.45;
      }
      .doc-banner {
        background: #0f172a;
        color: #ffffff;
        padding: 16px 20px;
        border-radius: 6px;
        margin-bottom: 14px;
      }
      .doc-banner h1 {
        margin: 0 0 4px 0;
        font-size: 18px;
      }
      .record-card {
        break-inside: avoid;
        page-break-inside: avoid;
        background: #f8fafc;
        border: 1px solid #cbd5e1;
        border-radius: 6px;
        padding: 15px 16px;
        margin-bottom: 16px;
      }
      .record-meta {
        font-size: 9.5px;
        color: #475569;
        margin: 0 0 6px 0;
      }
      code {
        font-family: monospace;
        background: #e2e8f0;
        padding: 1px 4px;
        border-radius: 3px;
      }
      .record-head {
        display: flex;
        justify-content: space-between;
        align-items: center;
        margin-bottom: 6px;
      }
      .record-title {
        font-weight: 700;
        font-size: 12px;
        color: #1e3a8a;
      }
      .record-badge {
        font-family: monospace;
        font-size: 9.5px;
        background: #dbeafe;
        color: #1e40af;
        padding: 2px 6px;
        border-radius: 4px;
      }
      p {
        margin: 0 0 8px 0;
      }
      table {
        width: 100%;
        border-collapse: collapse;
        margin-top: 6px;
        font-size: 10px;
      }
      th {
        background: #e2e8f0;
        text-align: left;
        padding: 5px 8px;
        border-bottom: 1px solid #94a3b8;
      }
      td {
        padding: 5px 8px;
        border-bottom: 1px solid #e2e8f0;
      }
      .num {
        text-align: right;
        font-family: monospace;
      }
    </style>
  </head>
  <body>
    <div class="doc-banner">
      <h1>Tier 6 High-Volume Stress Mega-Document</h1>
      <div>260 structured telemetry cards &amp; embedded tables for 50+ page throughput benchmarking</div>
    </div>
    ${sections.join("\n")}
  </body>
</html>`;
}

export const TIER6_STRESS_MEGADOC: ComplexityFixture = {
  id: "tier6-stress-megadoc",
  tier: 6,
  name: "50+ Page Stress Mega-Document",
  category: "Stress / High-Volume Throughput",
  description:
    "260 structured cards, paragraphs, and mini-tables spanning 50+ pages to benchmark sustained pagination throughput and linear memory stability.",
  html: buildMegaDocHtml(),
  pdfOptions: {
    format: "A4",
    printBackground: true,
    margin: { top: "14mm", right: "14mm", bottom: "14mm", left: "14mm" },
    tagged: false,
  },
  expectedMinPages: 50,
  expectedMaxPages: 140,
};

function buildDeepDomHtml(depth = 600): string {
  const open = "<div>".repeat(depth);
  const close = "</div>".repeat(depth);
  return `<!doctype html>
<html>
  <head><title>Deep DOM Stress</title></head>
  <body>
    <h1>Deep DOM Guard Test (${depth} levels)</h1>
    ${open}<p>DEEP_LEAF_CONTENT</p>${close}
  </body>
</html>`;
}

function buildExtremeColspanHtml(): string {
  const rows = Array.from(
    { length: 65 },
    (_, i) =>
      `<tr><td>HEADLESS_ROW_${String(i + 1).padStart(2, "0")}</td><td>Value ${
        i + 1
      }</td></tr>`,
  ).join("\n");

  return `<!doctype html>
<html>
  <head>
    <title>Extreme Colspan &amp; Headerless Multi-Page Table</title>
    <style>
      body { font-family: sans-serif; font-size: 12px; }
      table { width: 100%; border-collapse: collapse; margin-bottom: 16px; }
      td { border: 1px solid #cbd5e1; padding: 6px 8px; }
    </style>
  </head>
  <body>
    <h1>Extreme Colspan Guard</h1>
    <table>
      <tr>
        <td colspan="999999">EXTREME_COLSPAN_CELL</td>
      </tr>
      <tr>
        <td>Normal A</td>
        <td>Normal B</td>
      </tr>
    </table>
    <h2>Headerless Multi-Page Table</h2>
    <table>
      <tbody>
        ${rows}
      </tbody>
    </table>
  </body>
</html>`;
}

/**
 * Adversarial edge-case HTML documents verifying defensive guards (DOM depth
 * capping, malformed markup/CSS recovery, UTF-8 byte boundary safety, and
 * extreme colspan + headerless multi-page table pagination).
 */
export const ADVERSARIAL_CASES: {
  readonly deepDom: string;
  readonly malformedHtml: string;
  readonly multibyteUtf8: string;
  readonly extremeColspan: string;
} = {
  deepDom: buildDeepDomHtml(600),
  malformedHtml: `<!doctype html>
<html>
  <head>
    <title>Malformed HTML &amp; CSS Recovery</title>
    <style>
      .bad-calc { width: calc(ééé); opacity: NaN; color: not-a-color; }
      .broken-rule { font-size: ; padding: 10px 20px 30px 40px 50px; }
    </style>
  </head>
  <body>
    <h1>MALFORMED_RECOVERY_OK</h1>
    <div class="bad-calc">
      <p>Unclosed paragraph one
      <p>Unclosed paragraph two with <strong>unclosed bold
      <ul>
        <li>Unclosed item A
        <li>Unclosed item B
      </ul>
      <table>
        <tr><td>Unclosed cell 1<td>Unclosed cell 2
        <tr><td>Second row cell
      </table>
    </div>
    </div>
    </div>
    <p>TRAILING_TEXT_SURVIVED</p>
  </body>
</html>`,
  multibyteUtf8: `<!doctype html>
<html lang="en">
  <head>
    <meta charset="utf-8" />
    <title>Multibyte UTF-8 Safety</title>
    <style>
      body { font-family: sans-serif; font-size: 13px; line-height: 1.5; }
    </style>
  </head>
  <body>
    <h1>UTF8_BOUNDARY_TEST</h1>
    <p>Accented Latin: café naïve résumé über Ångström Łódź</p>
    <p>Currencies: €1,250.00 &bull; £940.50 &bull; ¥180,000</p>
    <p>Greek: ΑΒΓΔΕΖΗΘ &bull; Cyrillic: Привет мир</p>
    <p>Emoji &amp; Symbols: 🚀 📄 ✅ ⚡</p>
    <p>12345€_OFFSET_FIVE</p>
    <p>123456789Привет_OFFSET_NINE</p>
  </body>
</html>`,
  extremeColspan: buildExtremeColspanHtml(),
};
