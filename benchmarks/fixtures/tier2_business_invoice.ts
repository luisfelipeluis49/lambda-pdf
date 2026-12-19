import type { ComplexityFixture } from "../schema.ts";
import { generateBrandLogoPng } from "./png_gen.ts";

const LOGO_URI = generateBrandLogoPng(64);

interface LineItem {
  readonly sku: string;
  readonly description: string;
  readonly qty: number;
  readonly unitUsd: number;
}

const LINE_ITEMS: readonly LineItem[] = [
  {
    sku: "LP-CORE-01",
    description: "Lambda-PDF Serverless Engine License (Annual)",
    qty: 1,
    unitUsd: 1200.00,
  },
  {
    sku: "LP-WASM-02",
    description: "Multi-Region Edge Worker Deployment Pack",
    qty: 4,
    unitUsd: 180.00,
  },
  {
    sku: "LP-FONT-03",
    description: "Enterprise Embedded Typography Bundle",
    qty: 2,
    unitUsd: 145.00,
  },
  {
    sku: "LP-PDFUA-4",
    description: "Tagged PDF / Accessibility Compliance Module",
    qty: 1,
    unitUsd: 350.00,
  },
  {
    sku: "LP-GRID-05",
    description: "High-Density Financial Ledger Template Kit",
    qty: 2,
    unitUsd: 110.00,
  },
  {
    sku: "LP-CHRT-06",
    description: "Procedural Vector & Raster Charting Add-on",
    qty: 1,
    unitUsd: 240.00,
  },
  {
    sku: "LP-SIGN-07",
    description: "Deterministic Checksum Verification Pipeline",
    qty: 1,
    unitUsd: 195.00,
  },
  {
    sku: "LP-MIGR-08",
    description: "Puppeteer-to-Lambda-PDF Migration Advisory",
    qty: 6,
    unitUsd: 165.00,
  },
  {
    sku: "LP-PERF-09",
    description: "Cold-Start & Memory Footprint Audit (256MB)",
    qty: 2,
    unitUsd: 275.00,
  },
  {
    sku: "LP-STRM-10",
    description: "Streaming HTTP Response Integration Support",
    qty: 3,
    unitUsd: 130.00,
  },
  {
    sku: "LP-ARCH-11",
    description: "ARM64 Graviton Lambda Optimization Workshop",
    qty: 1,
    unitUsd: 420.00,
  },
  {
    sku: "LP-DOCS-12",
    description: "Custom Internal Engineering Runbook & Templates",
    qty: 1,
    unitUsd: 310.00,
  },
  {
    sku: "LP-TEST-13",
    description: "Automated Visual Regression CI Harness Setup",
    qty: 1,
    unitUsd: 290.00,
  },
  {
    sku: "LP-SLA-14",
    description: "Priority 24/7 Production SLA (Q4 2026)",
    qty: 1,
    unitUsd: 480.00,
  },
];

const subtotal = LINE_ITEMS.reduce(
  (acc, item) => acc + item.qty * item.unitUsd,
  0,
);
const tax = Math.round(subtotal * 0.0825 * 100) / 100;
const grandTotal = subtotal + tax;

function fmtUsd(amount: number): string {
  return `$${amount.toFixed(2).replace(/\B(?=(\d{3})+(?!\d))/g, ",")}`;
}

const rowsHtml = LINE_ITEMS.map((item, idx) => {
  const lineTotal = item.qty * item.unitUsd;
  const zebra = idx % 2 === 1 ? ' class="alt"' : "";
  return `<tr${zebra}>
    <td class="mono">${item.sku}</td>
    <td>${item.description}</td>
    <td class="num">${item.qty}</td>
    <td class="num">${fmtUsd(item.unitUsd)}</td>
    <td class="num">${fmtUsd(lineTotal)}</td>
  </tr>`;
}).join("\n");

const html = `<!doctype html>
<html lang="en">
  <head>
    <meta charset="utf-8" />
    <title>Invoice #INV-2026-0842 — CloudScale Systems</title>
    <style>
      :root {
        --brand-dark: #0f172a;
        --brand-blue: #1d4ed8;
        --brand-cyan: #0284c7;
        --surface: #f8fafc;
        --border: #cbd5e1;
        --muted: #64748b;
      }
      * { box-sizing: border-box; }
      body {
        margin: 0;
        padding: 0;
        font-family: sans-serif;
        color: #1e293b;
        font-size: 12px;
        line-height: 1.45;
      }
      .header-banner {
        background: linear-gradient(120deg, #0f172a, #1e3a8a, #0369a1);
        color: #ffffff;
        padding: 20px 24px;
        border-radius: 8px;
        display: flex;
        justify-content: space-between;
        align-items: center;
        box-shadow: 0 4px 14px rgba(15, 23, 42, 0.2);
      }
      .brand-block {
        display: flex;
        align-items: center;
        gap: 14px;
      }
      .brand-logo {
        display: block;
        width: 52px;
        height: 52px;
        border-radius: 8px;
      }
      .brand-title {
        margin: 0;
        font-size: 20px;
        font-weight: 700;
        letter-spacing: 0.3px;
      }
      .brand-sub {
        font-size: 11px;
        color: #cbd5e1;
        margin-top: 2px;
      }
      .invoice-meta {
        text-align: right;
      }
      .invoice-number {
        font-family: monospace;
        font-size: 15px;
        font-weight: 700;
      }
      .invoice-date {
        font-size: 11px;
        color: #e2e8f0;
        margin-top: 2px;
      }
      .summary-grid {
        display: grid;
        grid-template-columns: repeat(3, 1fr);
        gap: 12px;
        margin: 16px 0;
      }
      .card {
        background: var(--surface);
        border: 1px solid var(--border);
        border-radius: 8px;
        padding: 12px 14px;
        box-shadow: 0 2px 6px rgba(15, 23, 42, 0.06);
      }
      .card-wide {
        grid-column: span 2;
      }
      .card-label {
        font-size: 9px;
        font-weight: 700;
        text-transform: uppercase;
        letter-spacing: 0.8px;
        color: var(--muted);
        margin-bottom: 4px;
      }
      .card-total {
        font-size: 21px;
        font-weight: 700;
        color: var(--brand-blue);
        font-family: monospace;
      }
      .status-row {
        display: flex;
        gap: 8px;
        margin-top: 6px;
      }
      .pill {
        background: #dbeafe;
        color: #1e40af;
        font-size: 10px;
        font-weight: 700;
        padding: 2px 8px;
        border-radius: 6px;
      }
      table {
        width: 100%;
        border-collapse: collapse;
        margin-top: 10px;
        font-size: 11px;
      }
      th {
        background: #0f172a;
        color: #ffffff;
        text-align: left;
        padding: 8px 9px;
        font-size: 10px;
        text-transform: uppercase;
        letter-spacing: 0.5px;
      }
      td {
        padding: 7px 9px;
        border-bottom: 1px solid #e2e8f0;
      }
      tr.alt td {
        background: #f8fafc;
      }
      .mono {
        font-family: monospace;
        font-size: 10px;
        color: #334155;
      }
      .num {
        text-align: right;
        font-family: monospace;
      }
      .totals-label {
        text-align: right;
        font-weight: 700;
        color: #334155;
      }
      .grand-row td {
        background: #eff6ff;
        border-top: 2px solid var(--brand-blue);
        border-bottom: 2px solid var(--brand-blue);
        font-weight: 700;
        font-size: 12px;
        color: #0f172a;
      }
      .payment-notes {
        margin-top: 16px;
        padding: 12px 16px;
        border-left: 4px solid var(--brand-cyan);
        background: #f0f9ff;
        border-radius: 6px;
      }
      .payment-notes p {
        margin: 0 0 6px 0;
      }
      .payment-notes a {
        color: var(--brand-blue);
        font-weight: 700;
      }
    </style>
  </head>
  <body>
    <div class="header-banner">
      <div class="brand-block">
        <img class="brand-logo" src="${LOGO_URI}" alt="CloudScale Logo" />
        <div>
          <h1 class="brand-title">CloudScale Systems Inc.</h1>
          <div class="brand-sub">Serverless Infrastructure &amp; Document Engineering</div>
        </div>
      </div>
      <div class="invoice-meta">
        <div class="invoice-number">INV-2026-0842</div>
        <div class="invoice-date">Issued: December 19, 2026</div>
        <div class="invoice-date">Due: January 18, 2027 (Net 30)</div>
      </div>
    </div>

    <div class="summary-grid">
      <div class="card card-wide">
        <div class="card-label">Bill To</div>
        <div><strong>Northwind FinTech Holdings LLC</strong></div>
        <div>Attn: Marcus Vance, VP of Platform Engineering</div>
        <div>500 Howard Street, Floor 11, San Francisco, CA 94105</div>
        <div class="status-row">
          <span class="pill">NET 30</span>
          <span class="pill">PO #NW-2026-991</span>
          <span class="pill">USD</span>
        </div>
      </div>
      <div class="card">
        <div class="card-label">Balance Due</div>
        <div class="card-total">${fmtUsd(grandTotal)}</div>
        <div style="font-size: 10px; color: #475569; margin-top: 4px;">
          Includes 8.25% sales tax (${fmtUsd(tax)})
        </div>
      </div>
    </div>

    <table>
      <thead>
        <tr>
          <th style="width: 15%;">SKU</th>
          <th style="width: 47%;">Description</th>
          <th class="num" style="width: 8%;">Qty</th>
          <th class="num" style="width: 15%;">Unit Price</th>
          <th class="num" style="width: 15%;">Line Total</th>
        </tr>
      </thead>
      <tbody>
        ${rowsHtml}
        <tr>
          <td></td>
          <td colspan="3" class="totals-label">Subtotal</td>
          <td class="num">${fmtUsd(subtotal)}</td>
        </tr>
        <tr>
          <td></td>
          <td colspan="3" class="totals-label">Sales Tax (8.25%)</td>
          <td class="num">${fmtUsd(tax)}</td>
        </tr>
        <tr class="grand-row">
          <td></td>
          <td colspan="3" class="totals-label">Grand Total (USD)</td>
          <td class="num">${fmtUsd(grandTotal)}</td>
        </tr>
      </tbody>
    </table>

    <div class="payment-notes">
      <p>
        <strong>Wire &amp; Documentation:</strong> Please reference <code>INV-2026-0842</code> on all ACH/wire remittances.
        Package documentation and SLA terms are published at
        <a href="https://jsr.io/@pdfs/lambda-pdf">https://jsr.io/@pdfs/lambda-pdf</a>.
      </p>
      <p style="margin-bottom: 0; font-size: 11px; color: #475569;">
        Rendered deterministically with zero external network assets.
      </p>
    </div>
  </body>
</html>`;

export const TIER2_BUSINESS_INVOICE: ComplexityFixture = {
  id: "tier2-business-invoice",
  tier: 2,
  name: "Styled Business Invoice",
  category: "Billing / Finance",
  description:
    "A4 styled business invoice with CSS custom properties, Flexbox gradient header, procedural logo PNG, 3-column CSS Grid summary cards, 14-row itemized table with colspan totals, clickable URI link, and running header/footer.",
  html,
  pdfOptions: {
    format: "A4",
    printBackground: true,
    margin: { top: "20mm", right: "14mm", bottom: "20mm", left: "14mm" },
    displayHeaderFooter: true,
    headerTemplate:
      `<div style="font-size:9px; color:#64748b; width:100%; padding:0 14mm; display:flex; justify-content:space-between;">
        <span class="title"></span>
        <span>Issued 2026-12-19</span>
      </div>`,
    footerTemplate:
      `<div style="font-size:9px; color:#64748b; width:100%; padding:0 14mm; display:flex; justify-content:space-between;">
        <span>CloudScale Systems Inc. &bull; Tax ID 94-3829104</span>
        <span>Page <span class="pageNumber"></span> of <span class="totalPages"></span></span>
      </div>`,
    tagged: true,
  },
  expectedMinPages: 1,
  expectedMaxPages: 2,
};
