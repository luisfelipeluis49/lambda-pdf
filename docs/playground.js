// @pdfs/lambda-pdf — 100% Client-Side Skia WebAssembly Live Playground
// Zero backend, zero server calls. Compiles ./wasm/lambda_pdf_wasm.wasm directly
// in the browser and invokes the exact Rust/Skia C ABI used in production.

import { instantiateFromModule } from "./wasm/lambda_pdf_wasm_runtime.mjs";

const WASM_URL = "./wasm/lambda_pdf_wasm.wasm";
const CSS_DPI = 96;

const PAPER_FORMATS_INCHES = {
  letter: { width: 8.5, height: 11, label: "8.5 × 11 in" },
  legal: { width: 8.5, height: 14, label: "8.5 × 14 in" },
  tabloid: { width: 11, height: 17, label: "11 × 17 in" },
  ledger: { width: 17, height: 11, label: "17 × 11 in" },
  a3: { width: 11.6929, height: 16.5354, label: "297 × 420 mm" },
  a4: { width: 8.2677, height: 11.6929, label: "210 × 297 mm" },
  a5: { width: 5.8268, height: 8.2677, label: "148 × 210 mm" },
};

const UNIT_TO_PX = {
  "": 1,
  px: 1,
  in: CSS_DPI,
  cm: CSS_DPI / 2.54,
  mm: CSS_DPI / 25.4,
  pt: CSS_DPI / 72,
  pc: 16,
};

const CSS_LENGTH_RE = /^([+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?)\s*([a-z%]*)$/i;
const textEncoder = new TextEncoder();
const textDecoder = new TextDecoder("utf-8", { fatal: false });

const DEFAULT_HEADER_TEMPLATE = `<div style="width:100%;font-family:sans-serif;font-size:8px;color:#6f6a63;padding:0 12mm;display:flex;justify-content:space-between;align-items:center;border-bottom:0.5px solid #e6e2d8;padding-bottom:4px;">
  <span class="title"></span>
  <span class="date"></span>
</div>`;

const DEFAULT_FOOTER_TEMPLATE = `<div style="width:100%;font-family:sans-serif;font-size:8px;color:#6f6a63;padding:0 12mm;display:flex;justify-content:space-between;align-items:center;border-top:0.5px solid #e6e2d8;padding-top:4px;">
  <span>Generated with @pdfs/lambda-pdf (Skia Wasm)</span>
  <span>Page <span class="pageNumber"></span> of <span class="totalPages"></span></span>
</div>`;

/* -------------------------------------------------------------------------- */
/* 6 Production-Ready HTML/CSS Presets                                        */
/* -------------------------------------------------------------------------- */

function buildLedgerRows() {
  const rows = [
    ["2026-10-02", "JE-4101", "Cloud Infrastructure — AWS eu-west-1", "OpEx", "$14,820.00", "—", "$1,412,180.00"],
    ["2026-10-04", "JE-4102", "Enterprise Annual License — Northwind Bio", "Revenue", "—", "$86,400.00", "$1,498,580.00"],
    ["2026-10-07", "JE-4103", "Stripe Processing & FX Settlement Fees", "COGS", "$2,315.40", "—", "$1,496,264.60"],
    ["2026-10-10", "JE-4104", "Bi-Weekly Engineering Payroll Batch #21", "Payroll", "$112,450.00", "—", "$1,383,814.60"],
    ["2026-10-14", "JE-4105", "Usage Overages — FinTech API Cluster", "Revenue", "—", "$34,920.00", "$1,418,734.60"],
    ["2026-10-18", "JE-4106", "SOC 2 Type II Annual Penetration Audit", "Compliance", "$18,500.00", "—", "$1,400,234.60"],
    ["2026-10-21", "JE-4107", "Enterprise Expansion — Meridian Logistics", "Revenue", "—", "$52,000.00", "$1,452,234.60"],
    ["2026-10-24", "JE-4108", "Bi-Weekly Engineering Payroll Batch #22", "Payroll", "$112,450.00", "—", "$1,339,784.60"],
    ["2026-10-29", "JE-4109", "Cloudflare Workers Enterprise Edge Bandwidth", "COGS", "$1,240.00", "—", "$1,338,544.60"],
    ["2026-11-02", "JE-4110", "Monthly SaaS Subscriptions — Cohort A", "Revenue", "—", "$128,650.00", "$1,467,194.60"],
    ["2026-11-05", "JE-4111", "AWS Lambda Savings Plan Amortization", "COGS", "$4,190.00", "—", "$1,463,004.60"],
    ["2026-11-07", "JE-4112", "Bi-Weekly Engineering Payroll Batch #23", "Payroll", "$114,900.00", "—", "$1,348,104.60"],
    ["2026-11-11", "JE-4113", "Enterprise Renewal — Helios Energy AG", "Revenue", "—", "$94,500.00", "$1,442,604.60"],
    ["2026-11-14", "JE-4114", "Observability & Distributed Tracing Suite", "OpEx", "$3,840.00", "—", "$1,438,764.60"],
    ["2026-11-18", "JE-4115", "Commercial Office Lease — Lisbon Hub", "Facilities", "$9,600.00", "—", "$1,429,164.60"],
    ["2026-11-21", "JE-4116", "Bi-Weekly Engineering Payroll Batch #24", "Payroll", "$114,900.00", "—", "$1,314,264.60"],
    ["2026-11-25", "JE-4117", "High-Volume Invoice Batch API — Verve Pay", "Revenue", "—", "$61,300.00", "$1,375,564.60"],
    ["2026-11-28", "JE-4118", "Hardware Provisioning — Build Fleet ARM64", "CapEx", "$7,420.00", "—", "$1,368,144.60"],
    ["2026-12-01", "JE-4119", "Monthly SaaS Subscriptions — Cohort B", "Revenue", "—", "$141,280.00", "$1,509,424.60"],
    ["2026-12-04", "JE-4120", "External Legal — EU Data Processing Addendum", "Legal", "$6,150.00", "—", "$1,503,274.60"],
    ["2026-12-05", "JE-4121", "Bi-Weekly Engineering Payroll Batch #25", "Payroll", "$116,200.00", "—", "$1,387,074.60"],
    ["2026-12-09", "JE-4122", "Enterprise Multi-Year Contract — Kestrel Bank", "Revenue", "—", "$148,000.00", "$1,535,074.60"],
    ["2026-12-12", "JE-4123", "Zero-Downtime Edge Telemetry & Backups", "COGS", "$2,980.00", "—", "$1,532,094.60"],
    ["2026-12-15", "JE-4124", "Q4 Sales Commission Accrual Settlement", "Payroll", "$24,600.00", "—", "$1,507,494.60"],
    ["2026-12-18", "JE-4125", "Annual Volume True-Up — Solis Healthcare", "Revenue", "—", "$79,400.00", "$1,586,894.60"],
    ["2026-12-19", "JE-4126", "Bi-Weekly Engineering Payroll Batch #26", "Payroll", "$116,200.00", "—", "$1,470,694.60"],
    ["2026-12-20", "JE-4127", "Interest Income — Treasury Money Market", "Other", "—", "$11,840.00", "$1,482,534.60"],
    ["2026-12-21", "JE-4128", "Year-End External Financial Audit Retainer", "Compliance", "$14,000.00", "—", "$1,468,534.60"],
    ["2026-12-23", "JE-4129", "PDF/A Archival Compliance Add-On — Atlas Re", "Revenue", "—", "$43,200.00", "$1,511,734.60"],
    ["2026-12-28", "JE-4130", "Quarterly Cloud Compute Reserve Adjustment", "COGS", "$3,410.00", "—", "$1,508,324.60"],
  ];
  return rows.map(([date, ref, desc, cat, debit, credit, bal]) => `        <tr>
          <td class="mono">${date}</td>
          <td class="mono muted">${ref}</td>
          <td>${desc}</td>
          <td><span class="cat">${cat}</span></td>
          <td class="num">${debit}</td>
          <td class="num credit">${credit}</td>
          <td class="num bold">${bal}</td>
        </tr>`).join("\n");
}

const PRESETS = {
  invoice: {
    name: "Business Invoice",
    filename: "lambda-pdf-invoice.pdf",
    options: {
      format: "A4",
      landscape: false,
      printBackground: true,
      scale: 1.0,
      margin: { top: "10mm", right: "10mm", bottom: "10mm", left: "10mm" },
      displayHeaderFooter: false,
      headerTemplate: DEFAULT_HEADER_TEMPLATE,
      footerTemplate: DEFAULT_FOOTER_TEMPLATE,
      tagged: true,
      pdfA: false,
    },
    html: `<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <title>Invoice INV-2026-0842</title>
  <style>
    * { box-sizing: border-box; margin: 0; padding: 0; }
    body {
      font-family: "Inter", -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif;
      color: #141413;
      background: #ffffff;
      font-size: 13px;
      line-height: 1.5;
    }
    .sheet {
      border: 1px solid #e6e2d8;
      border-radius: 12px;
      overflow: hidden;
    }
    .banner {
      background: linear-gradient(135deg, #141413 0%, #2c2825 65%, #6e2912 100%);
      color: #faf9f5;
      padding: 28px 32px;
      display: flex;
      justify-content: space-between;
      align-items: flex-start;
    }
    .brand {
      display: flex;
      align-items: center;
      gap: 10px;
      font-size: 19px;
      font-weight: 700;
      letter-spacing: -0.02em;
    }
    .mark {
      width: 30px;
      height: 30px;
      border-radius: 7px;
      background: #c2461f;
      color: #fff;
      display: flex;
      align-items: center;
      justify-content: center;
      font-weight: 700;
      font-size: 16px;
    }
    .brand-sub {
      color: #c8c3b8;
      font-size: 11px;
      margin-top: 6px;
    }
    .inv-meta { text-align: right; }
    .inv-label {
      font-size: 11px;
      text-transform: uppercase;
      letter-spacing: 0.1em;
      color: #efb49b;
      font-weight: 600;
    }
    .inv-num {
      font-family: monospace;
      font-size: 20px;
      font-weight: 700;
      margin-top: 2px;
    }
    .status-badge {
      display: inline-block;
      margin-top: 8px;
      padding: 3px 10px;
      border-radius: 999px;
      background: rgba(47, 110, 78, 0.25);
      border: 1px solid #63b98c;
      color: #c9f0db;
      font-size: 10.5px;
      font-weight: 600;
      letter-spacing: 0.04em;
      text-transform: uppercase;
    }
    .content { padding: 28px 32px; }
    .parties {
      display: grid;
      grid-template-columns: 1fr 1fr 1fr;
      gap: 20px;
      padding-bottom: 22px;
      border-bottom: 1px solid #e6e2d8;
      margin-bottom: 22px;
    }
    .kicker {
      font-size: 10px;
      font-weight: 700;
      text-transform: uppercase;
      letter-spacing: 0.08em;
      color: #6f6a63;
      margin-bottom: 6px;
    }
    .party-name { font-weight: 700; font-size: 14px; color: #141413; margin-bottom: 2px; }
    .muted { color: #57534e; font-size: 12px; }
    .meta-row {
      display: flex;
      justify-content: space-between;
      font-size: 12px;
      padding: 3px 0;
    }
    .meta-row strong { font-family: monospace; color: #141413; }
    table {
      width: 100%;
      border-collapse: collapse;
      margin-bottom: 22px;
    }
    th {
      text-align: left;
      font-size: 10.5px;
      text-transform: uppercase;
      letter-spacing: 0.06em;
      color: #57534e;
      background: #faf9f5;
      padding: 10px 12px;
      border-top: 1px solid #e6e2d8;
      border-bottom: 1px solid #d6d1c4;
    }
    td {
      padding: 12px;
      border-bottom: 1px solid #ece8de;
      vertical-align: top;
    }
    .num { text-align: right; font-family: monospace; white-space: nowrap; }
    .item-title { font-weight: 600; color: #141413; }
    .item-desc { font-size: 11.5px; color: #6f6a63; margin-top: 2px; }
    .summary-grid {
      display: grid;
      grid-template-columns: 1.25fr 0.75fr;
      gap: 24px;
      align-items: start;
    }
    .payment-box {
      background: #faf9f5;
      border: 1px solid #e6e2d8;
      border-radius: 8px;
      padding: 14px 16px;
    }
    .payment-box p { font-size: 11.5px; color: #57534e; margin-top: 4px; }
    .totals {
      border: 1px solid #e6e2d8;
      border-radius: 8px;
      overflow: hidden;
    }
    .tot-row {
      display: flex;
      justify-content: space-between;
      padding: 9px 14px;
      border-bottom: 1px solid #ece8de;
      font-size: 12.5px;
    }
    .tot-row .val { font-family: monospace; font-weight: 600; }
    .tot-grand {
      background: #fbeee7;
      border-bottom: 0;
      padding: 12px 14px;
      font-weight: 700;
      font-size: 14px;
      color: #a63a17;
    }
    .foot {
      margin-top: 24px;
      padding-top: 14px;
      border-top: 1px solid #e6e2d8;
      display: flex;
      justify-content: space-between;
      font-size: 11px;
      color: #6f6a63;
    }
  </style>
</head>
<body>
  <div class="sheet">
    <div class="banner">
      <div>
        <div class="brand"><span class="mark">A</span> Atelier Cloud Systems</div>
        <div class="brand-sub">Av. da Liberdade 240 · 1250-148 Lisbon · VAT PT509842110</div>
      </div>
      <div class="inv-meta">
        <div class="inv-label">Tax Invoice</div>
        <div class="inv-num">INV-2026-0842</div>
        <div class="status-badge">Paid · Wire Confirmed</div>
      </div>
    </div>

    <div class="content">
      <div class="parties">
        <div>
          <div class="kicker">Billed To</div>
          <div class="party-name">Northwind Precision Labs Inc.</div>
          <div class="muted">548 Market Street, Suite 41200</div>
          <div class="muted">San Francisco, CA 94104, USA</div>
          <div class="muted">billing@northwindlabs.example</div>
        </div>
        <div>
          <div class="kicker">Project Reference</div>
          <div class="party-name">Serverless PDF Pipeline</div>
          <div class="muted">PO #NW-2026-194</div>
          <div class="muted">AWS Lambda 128 MB + CF Workers</div>
        </div>
        <div>
          <div class="kicker">Invoice Details</div>
          <div class="meta-row"><span class="muted">Issued</span><strong>2026-12-20</strong></div>
          <div class="meta-row"><span class="muted">Due Date</span><strong>2026-01-19</strong></div>
          <div class="meta-row"><span class="muted">Currency</span><strong>USD ($)</strong></div>
          <div class="meta-row"><span class="muted">Terms</span><strong>Net 30</strong></div>
        </div>
      </div>

      <table>
        <thead>
          <tr>
            <th style="width:48%">Description</th>
            <th class="num" style="width:12%">Qty</th>
            <th class="num" style="width:20%">Unit Price</th>
            <th class="num" style="width:20%">Amount</th>
          </tr>
        </thead>
        <tbody>
          <tr>
            <td>
              <div class="item-title">Skia Wasm PDF Architecture &amp; Puppeteer Migration</div>
              <div class="item-desc">Replaced 280 MB Chromium Lambda containers with 3.72 MB @pdfs/lambda-pdf bundle.</div>
            </td>
            <td class="num">1</td>
            <td class="num">$4,800.00</td>
            <td class="num">$4,800.00</td>
          </tr>
          <tr>
            <td>
              <div class="item-title">PDF/A-3b Factur-X &amp; ZUGFeRD XML Compliance</div>
              <div class="item-desc">Automated hybrid XML attachment embedding, sRGB ICC intent, and XMP validation.</div>
            </td>
            <td class="num">1</td>
            <td class="num">$2,400.00</td>
            <td class="num">$2,400.00</td>
          </tr>
          <tr>
            <td>
              <div class="item-title">Cloudflare Workers Edge Rollout (wasm-lite)</div>
              <div class="item-desc">Zero-cold-start global edge rendering under 2.44 MiB Free Plan upload cap.</div>
            </td>
            <td class="num">12 hrs</td>
            <td class="num">$175.00</td>
            <td class="num">$2,100.00</td>
          </tr>
          <tr>
            <td>
              <div class="item-title">Observability, SSRF Security Policy &amp; Load Verification</div>
              <div class="item-desc">1M invoice benchmark validation at $0.28/1M compute cost (91.0% savings).</div>
            </td>
            <td class="num">6 hrs</td>
            <td class="num">$160.00</td>
            <td class="num">$960.00</td>
          </tr>
        </tbody>
      </table>

      <div class="summary-grid">
        <div class="payment-box">
          <div class="kicker">Settlement Instructions</div>
          <p><strong>Bank:</strong> Mercury Commercial Treasury (ABA 021000021)</p>
          <p><strong>Account:</strong> 4092-8812-0041 · <strong>SWIFT:</strong> MRCYUS33</p>
          <p>Include invoice number <strong>INV-2026-0842</strong> on all wire remittances. Thank you for partnering with Atelier Cloud Systems.</p>
        </div>
        <div class="totals">
          <div class="tot-row"><span>Subtotal</span><span class="val">$10,260.00</span></div>
          <div class="tot-row"><span>Partner Discount (5%)</span><span class="val">-$513.00</span></div>
          <div class="tot-row"><span>Tax (0% Export Reverse Charge)</span><span class="val">$0.00</span></div>
          <div class="tot-row tot-grand"><span>Total Paid</span><span class="val">$9,747.00</span></div>
        </div>
      </div>

      <div class="foot">
        <span>Rendered client-side in Skia WebAssembly · @pdfs/lambda-pdf v0.8.7</span>
        <span>Page 1 of 1</span>
      </div>
    </div>
  </div>
</body>
</html>`,
  },

  resume: {
    name: "Modern Executive Resume",
    filename: "lambda-pdf-resume.pdf",
    options: {
      format: "A4",
      landscape: false,
      printBackground: true,
      scale: 1.0,
      margin: { top: "0mm", right: "0mm", bottom: "0mm", left: "0mm" },
      displayHeaderFooter: false,
      headerTemplate: DEFAULT_HEADER_TEMPLATE,
      footerTemplate: DEFAULT_FOOTER_TEMPLATE,
      tagged: true,
      pdfA: false,
    },
    html: `<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <title>Elena Vance — Staff Systems Engineer</title>
  <style>
    * { box-sizing: border-box; margin: 0; padding: 0; }
    body {
      font-family: "Inter", -apple-system, sans-serif;
      color: #141413;
      background: #ffffff;
      font-size: 12px;
      line-height: 1.5;
    }
    .page {
      display: grid;
      grid-template-columns: 235px 1fr;
      min-height: 1122px;
    }
    .sidebar {
      background: #1a1918;
      color: #e6e2d8;
      padding: 34px 24px;
      display: flex;
      flex-direction: column;
      gap: 24px;
    }
    .monogram {
      width: 46px;
      height: 46px;
      border-radius: 10px;
      background: #c2461f;
      color: #fff;
      font-family: Georgia, serif;
      font-size: 22px;
      display: flex;
      align-items: center;
      justify-content: center;
      margin-bottom: 12px;
    }
    .name {
      font-family: Georgia, serif;
      font-size: 24px;
      line-height: 1.1;
      color: #faf9f5;
      font-weight: 400;
    }
    .role {
      font-size: 11.5px;
      color: #efb49b;
      margin-top: 6px;
      font-weight: 500;
      letter-spacing: 0.02em;
    }
    .side-head {
      font-family: monospace;
      font-size: 10px;
      text-transform: uppercase;
      letter-spacing: 0.1em;
      color: #9e988e;
      padding-bottom: 6px;
      border-bottom: 1px solid #302e2b;
      margin-bottom: 10px;
    }
    .contact-list {
      list-style: none;
      display: flex;
      flex-direction: column;
      gap: 6px;
      font-size: 11.5px;
      color: #d6d1c4;
    }
    .pill-wrap {
      display: flex;
      flex-wrap: wrap;
      gap: 5px;
    }
    .pill {
      font-family: monospace;
      font-size: 10px;
      padding: 3px 8px;
      border-radius: 999px;
      background: #292724;
      border: 1px solid #3b3833;
      color: #f4f1ea;
    }
    .edu-title { font-weight: 600; color: #faf9f5; font-size: 11.5px; }
    .edu-sub { color: #b5afa4; font-size: 11px; margin-top: 2px; }

    .main {
      padding: 34px 36px;
      display: flex;
      flex-direction: column;
      gap: 22px;
    }
    .sec-title {
      font-family: monospace;
      font-size: 10.5px;
      text-transform: uppercase;
      letter-spacing: 0.1em;
      color: #a63a17;
      border-bottom: 1px solid #e6e2d8;
      padding-bottom: 5px;
      margin-bottom: 12px;
      font-weight: 600;
    }
    .summary { color: #3f3c38; font-size: 12.5px; line-height: 1.6; }
    .metrics {
      display: grid;
      grid-template-columns: repeat(3, 1fr);
      gap: 10px;
    }
    .metric {
      background: #faf9f5;
      border: 1px solid #e6e2d8;
      border-radius: 8px;
      padding: 10px 12px;
    }
    .metric-val {
      font-family: Georgia, serif;
      font-size: 20px;
      color: #a63a17;
      line-height: 1.1;
    }
    .metric-lbl { font-size: 10.5px; color: #57534e; margin-top: 3px; }
    .job { margin-bottom: 16px; }
    .job:last-child { margin-bottom: 0; }
    .job-head {
      display: flex;
      justify-content: space-between;
      align-items: baseline;
      gap: 12px;
    }
    .job-role { font-weight: 700; font-size: 13.5px; color: #141413; }
    .job-date { font-family: monospace; font-size: 10.5px; color: #6f6a63; }
    .job-co { font-size: 11.5px; color: #a63a17; font-weight: 600; margin: 2px 0 6px; }
    .bullets {
      padding-left: 16px;
      color: #3f3c38;
      font-size: 11.8px;
    }
    .bullets li { margin-bottom: 4px; }
  </style>
</head>
<body>
  <div class="page">
    <aside class="sidebar">
      <div>
        <div class="monogram">EV</div>
        <h1 class="name">Elena Vance</h1>
        <div class="role">Staff Systems &amp; WebAssembly Engineer</div>
      </div>

      <div>
        <div class="side-head">Contact</div>
        <ul class="contact-list">
          <li>Zurich, Switzerland (CET)</li>
          <li>elena.vance@systems.example</li>
          <li>github.com/elenavance</li>
          <li>+41 44 580 19 42</li>
        </ul>
      </div>

      <div>
        <div class="side-head">Core Stack</div>
        <div class="pill-wrap">
          <span class="pill">Rust</span>
          <span class="pill">WebAssembly</span>
          <span class="pill">Skia / HarfBuzz</span>
          <span class="pill">TypeScript</span>
          <span class="pill">AWS Lambda</span>
          <span class="pill">CF Workers</span>
          <span class="pill">Kubernetes</span>
          <span class="pill">PostgreSQL</span>
          <span class="pill">PDF/A-3b</span>
        </div>
      </div>

      <div>
        <div class="side-head">Education</div>
        <div class="edu-title">M.Sc. Computer Science</div>
        <div class="edu-sub">ETH Zurich · Distributed Systems</div>
        <div class="edu-sub">2014 – 2016 · Distinction</div>
      </div>

      <div>
        <div class="side-head">Languages</div>
        <ul class="contact-list">
          <li>English — Native / Bilingual</li>
          <li>German — Professional (C1)</li>
          <li>Portuguese — Conversational</li>
        </ul>
      </div>
    </aside>

    <main class="main">
      <section>
        <div class="sec-title">Executive Summary</div>
        <p class="summary">
          Systems architect with 10+ years building ultra-low-latency document rendering pipelines, WebAssembly runtimes, and serverless financial infrastructure. Specialized in replacing bloated headless-browser fleets with deterministic Rust + Skia engines that cut cloud bills by 90%+ while improving p99 latency and PDF/A compliance.
        </p>
      </section>

      <section class="metrics">
        <div class="metric">
          <div class="metric-val">91.0%</div>
          <div class="metric-lbl">AWS Lambda bill reduction</div>
        </div>
        <div class="metric">
          <div class="metric-val">20.4 ms</div>
          <div class="metric-lbl">Median PDF render latency</div>
        </div>
        <div class="metric">
          <div class="metric-val">42M+</div>
          <div class="metric-lbl">Monthly compliant invoices</div>
        </div>
      </section>

      <section>
        <div class="sec-title">Experience</div>

        <div class="job">
          <div class="job-head">
            <span class="job-role">Staff Systems Engineer, Document Platform</span>
            <span class="job-date">2023 – Present</span>
          </div>
          <div class="job-co">Helvetia FinTech AG · Zurich</div>
          <ul class="bullets">
            <li>Migrated 18 microservice PDF generators from 2 GB Puppeteer containers to 128 MB arm64 AWS Lambda functions running Rust + Skia WebAssembly, cutting annual compute spend by $148K.</li>
            <li>Implemented ISO 19005-3 PDF/A-3b Factur-X/ZUGFeRD hybrid invoicing and PAdES detached digital signatures across 14 European banking partners.</li>
            <li>Reduced cold-start latency from 1.9 s to 166 ms and eliminated 100% of Chromium OOM restarts during month-end billing peaks.</li>
          </ul>
        </div>

        <div class="job">
          <div class="job-head">
            <span class="job-role">Senior Distributed Systems Engineer</span>
            <span class="job-date">2019 – 2023</span>
          </div>
          <div class="job-co">Meridian Edge Networks · London</div>
          <ul class="bullets">
            <li>Designed a multi-region Cloudflare Workers edge rendering tier handling 12,000 req/s with strict SSRF isolation and sub-3 MiB Wasm bundle budgets.</li>
            <li>Authored an open-source CSS Grid/Flexbox pagination benchmark suite comparing layout fidelity and text extraction parity against Chromium.</li>
            <li>Led a team of 6 engineers delivering real-time billing statements with automated PDF/UA-1 screen-reader tagging.</li>
          </ul>
        </div>

        <div class="job">
          <div class="job-head">
            <span class="job-role">Software Engineer, Graphics &amp; Typography</span>
            <span class="job-date">2016 – 2019</span>
          </div>
          <div class="job-co">Kestrel Publishing Systems · Munich</div>
          <ul class="bullets">
            <li>Built HarfBuzz text shaping and OpenType variable-font subsetting pipelines supporting Latin, Cyrillic, Greek, Arabic RTL, and CJK scripts.</li>
            <li>Decreased archived PDF file sizes by 62% through Form XObject deduplication and adaptive JPEG downsampling.</li>
          </ul>
        </div>
      </section>

      <section>
        <div class="sec-title">Selected Open Source &amp; Talks</div>
        <ul class="bullets">
          <li><strong>WasmCon Europe 2026:</strong> "Compiling Skia &amp; HarfBuzz to 2.4 MiB of WebAssembly for Serverless PDFs."</li>
          <li><strong>Maintainer:</strong> Contributor to Rust typography, CSS pagination, and PDF/A verification tooling.</li>
        </ul>
      </section>
    </main>
  </div>
</body>
</html>`,
  },

  label: {
    name: "Thermal Shipping Label",
    filename: "lambda-pdf-shipping-label.pdf",
    options: {
      format: "Custom",
      width: "100mm",
      height: "150mm",
      landscape: false,
      printBackground: true,
      scale: 1.0,
      margin: { top: "4mm", right: "4mm", bottom: "4mm", left: "4mm" },
      displayHeaderFooter: false,
      headerTemplate: DEFAULT_HEADER_TEMPLATE,
      footerTemplate: DEFAULT_FOOTER_TEMPLATE,
      tagged: true,
      pdfA: false,
    },
    html: `<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <title>Shipping Label — LPX 9400 1118 9956</title>
  <style>
    * { box-sizing: border-box; margin: 0; padding: 0; }
    body {
      font-family: "Inter", Arial, sans-serif;
      color: #000000;
      background: #ffffff;
      font-size: 11px;
      line-height: 1.3;
    }
    .label {
      border: 2.5px solid #000;
      display: flex;
      flex-direction: column;
    }
    .top {
      display: grid;
      grid-template-columns: 78px 1fr;
      border-bottom: 2.5px solid #000;
    }
    .service-box {
      background: #000;
      color: #fff;
      font-size: 44px;
      font-weight: 800;
      display: flex;
      align-items: center;
      justify-content: center;
      padding: 8px;
      letter-spacing: -0.04em;
    }
    .service-info {
      padding: 8px 10px;
      display: flex;
      flex-direction: column;
      justify-content: space-between;
    }
    .carrier {
      font-size: 15px;
      font-weight: 800;
      text-transform: uppercase;
      letter-spacing: 0.03em;
    }
    .meta-grid {
      display: flex;
      justify-content: space-between;
      font-family: monospace;
      font-size: 10px;
      margin-top: 6px;
    }
    .row {
      padding: 8px 10px;
      border-bottom: 1.5px solid #000;
    }
    .from-grid {
      display: grid;
      grid-template-columns: 1.25fr 0.75fr;
      gap: 8px;
    }
    .kicker {
      font-family: monospace;
      font-size: 8.5px;
      font-weight: 700;
      text-transform: uppercase;
      letter-spacing: 0.06em;
      color: #333;
      margin-bottom: 2px;
    }
    .to-block {
      padding: 10px 10px 12px;
      border-bottom: 2.5px solid #000;
    }
    .to-name {
      font-size: 15px;
      font-weight: 800;
      text-transform: uppercase;
    }
    .to-addr {
      font-size: 12.5px;
      font-weight: 600;
      margin-top: 2px;
    }
    .routing {
      display: grid;
      grid-template-columns: 1fr 94px;
      border-bottom: 2.5px solid #000;
    }
    .route-code {
      padding: 8px 10px;
      font-family: monospace;
      font-size: 20px;
      font-weight: 800;
      letter-spacing: 0.04em;
    }
    .zone-box {
      border-left: 2px solid #000;
      padding: 6px 8px;
      text-align: center;
      background: #f2f2f2;
    }
    .zone-num {
      font-size: 22px;
      font-weight: 800;
      line-height: 1;
    }
    .barcode-sec {
      padding: 12px 10px 10px;
      text-align: center;
      border-bottom: 1.5px solid #000;
    }
    .barcode-title {
      font-size: 10px;
      font-weight: 800;
      letter-spacing: 0.1em;
      text-transform: uppercase;
      margin-bottom: 6px;
    }
    .tracking-num {
      font-family: monospace;
      font-size: 13px;
      font-weight: 700;
      letter-spacing: 0.08em;
      margin-top: 6px;
    }
    .footer-row {
      display: flex;
      justify-content: space-between;
      align-items: center;
      padding: 7px 10px;
      font-family: monospace;
      font-size: 9px;
    }
    .badge {
      border: 1.5px solid #000;
      padding: 2px 6px;
      font-weight: 800;
      font-size: 9px;
    }
  </style>
</head>
<body>
  <div class="label">
    <div class="top">
      <div class="service-box">P</div>
      <div class="service-info">
        <div>
          <div class="carrier">Lambda Express · Priority Air</div>
          <div style="font-size:10px;margin-top:1px;">203 DPI Thermal Vector Label (100 × 150 mm)</div>
        </div>
        <div class="meta-grid">
          <span>WT: 2.40 KG</span>
          <span>DIM: 32×24×12 CM</span>
          <span>PKG 1 OF 1</span>
        </div>
      </div>
    </div>

    <div class="row from-grid">
      <div>
        <div class="kicker">Ship From</div>
        <div><strong>LAMBDA FULFILLMENT HUB #04</strong></div>
        <div>720 Industrial Parkway, Dock B</div>
        <div>Newark, NJ 07105 · US</div>
      </div>
      <div style="text-align:right;font-family:monospace;font-size:9.5px;">
        <div class="kicker">Ship Date</div>
        <div><strong>2026-12-20</strong></div>
        <div>REF: ORD-88491</div>
        <div>BILL: PREPAID</div>
      </div>
    </div>

    <div class="to-block">
      <div class="kicker">Ship To</div>
      <div class="to-name">MARIA FERNANDES / ATLAS ROBOTICS</div>
      <div class="to-addr">1840 MISSION ST, SUITE 300</div>
      <div class="to-addr">SAN FRANCISCO, CA 94103-3511</div>
      <div style="margin-top:4px;font-family:monospace;font-size:10px;">TEL: +1 (415) 555-0194 · SIGNATURE REQUIRED</div>
    </div>

    <div class="routing">
      <div class="route-code">US-SFO 941-03</div>
      <div class="zone-box">
        <div class="kicker" style="margin:0;">Zone</div>
        <div class="zone-num">08</div>
      </div>
    </div>

    <div class="barcode-sec">
      <div class="barcode-title">LPX Tracking — Vector SVG Code-128</div>
      <svg width="310" height="86" viewBox="0 0 310 86" xmlns="http://www.w3.org/2000/svg" role="img" aria-label="Tracking barcode">
        <rect width="310" height="86" fill="#ffffff"/>
        <g fill="#000000">
          <rect x="14" y="4" width="4" height="78"/><rect x="21" y="4" width="2" height="78"/><rect x="26" y="4" width="6" height="78"/>
          <rect x="36" y="4" width="2" height="78"/><rect x="41" y="4" width="4" height="78"/><rect x="48" y="4" width="2" height="78"/>
          <rect x="54" y="4" width="6" height="78"/><rect x="63" y="4" width="2" height="78"/><rect x="69" y="4" width="4" height="78"/>
          <rect x="76" y="4" width="4" height="78"/><rect x="84" y="4" width="2" height="78"/><rect x="89" y="4" width="6" height="78"/>
          <rect x="98" y="4" width="2" height="78"/><rect x="103" y="4" width="4" height="78"/><rect x="111" y="4" width="6" height="78"/>
          <rect x="120" y="4" width="2" height="78"/><rect x="125" y="4" width="2" height="78"/><rect x="131" y="4" width="6" height="78"/>
          <rect x="140" y="4" width="4" height="78"/><rect x="147" y="4" width="2" height="78"/><rect x="153" y="4" width="4" height="78"/>
          <rect x="160" y="4" width="6" height="78"/><rect x="169" y="4" width="2" height="78"/><rect x="175" y="4" width="4" height="78"/>
          <rect x="182" y="4" width="2" height="78"/><rect x="188" y="4" width="6" height="78"/><rect x="197" y="4" width="2" height="78"/>
          <rect x="202" y="4" width="4" height="78"/><rect x="210" y="4" width="4" height="78"/><rect x="217" y="4" width="6" height="78"/>
          <rect x="226" y="4" width="2" height="78"/><rect x="232" y="4" width="4" height="78"/><rect x="239" y="4" width="2" height="78"/>
          <rect x="245" y="4" width="6" height="78"/><rect x="254" y="4" width="2" height="78"/><rect x="260" y="4" width="4" height="78"/>
          <rect x="267" y="4" width="6" height="78"/><rect x="276" y="4" width="2" height="78"/><rect x="281" y="4" width="4" height="78"/>
          <rect x="288" y="4" width="6" height="78"/>
        </g>
      </svg>
      <div class="tracking-num">9400 1118 9956 2841 7730 14</div>
    </div>

    <div class="footer-row">
      <span>@pdfs/lambda-pdf · Skia Vector</span>
      <span class="badge">HANDLE WITH CARE</span>
    </div>
  </div>
</body>
</html>`,
  },

  ledger: {
    name: "Multi-Page Financial Ledger",
    filename: "lambda-pdf-financial-ledger.pdf",
    options: {
      format: "A4",
      landscape: false,
      printBackground: true,
      scale: 1.0,
      margin: { top: "20mm", right: "12mm", bottom: "20mm", left: "12mm" },
      displayHeaderFooter: true,
      headerTemplate: `<div style="width:100%;font-family:sans-serif;font-size:8px;color:#57534e;padding:0 12mm 5px;display:flex;justify-content:space-between;align-items:center;border-bottom:0.5px solid #d6d1c4;">
  <span><strong>NORTHWIND TREASURY</strong> · <span class="title"></span></span>
  <span class="date"></span>
</div>`,
      footerTemplate: `<div style="width:100%;font-family:sans-serif;font-size:8px;color:#57534e;padding:5px 12mm 0;display:flex;justify-content:space-between;align-items:center;border-top:0.5px solid #d6d1c4;">
  <span>Confidential · Audited General Ledger Statement</span>
  <span>Page <span class="pageNumber"></span> of <span class="totalPages"></span></span>
</div>`,
      tagged: true,
      pdfA: false,
    },
    html: `<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <title>Q4 2026 General Ledger Statement</title>
  <style>
    * { box-sizing: border-box; margin: 0; padding: 0; }
    body {
      font-family: "Inter", -apple-system, sans-serif;
      color: #141413;
      background: #ffffff;
      font-size: 11px;
      line-height: 1.45;
    }
    .header {
      display: flex;
      justify-content: space-between;
      align-items: flex-end;
      padding-bottom: 14px;
      border-bottom: 2px solid #141413;
      margin-bottom: 18px;
    }
    h1 {
      font-family: Georgia, serif;
      font-size: 24px;
      font-weight: 400;
      letter-spacing: -0.02em;
    }
    .sub { color: #57534e; font-size: 11px; margin-top: 3px; }
    .period {
      font-family: monospace;
      font-size: 11px;
      background: #f4f1ea;
      border: 1px solid #d6d1c4;
      padding: 5px 10px;
      border-radius: 6px;
    }
    .kpi-grid {
      display: grid;
      grid-template-columns: repeat(4, 1fr);
      gap: 10px;
      margin-bottom: 20px;
      page-break-inside: avoid;
      break-inside: avoid;
    }
    .kpi {
      background: #faf9f5;
      border: 1px solid #e6e2d8;
      border-radius: 8px;
      padding: 10px 12px;
    }
    .kpi-k { font-size: 9.5px; text-transform: uppercase; letter-spacing: 0.06em; color: #6f6a63; }
    .kpi-v { font-family: monospace; font-size: 14px; font-weight: 700; margin-top: 4px; color: #141413; }
    .kpi-v.pos { color: #2f6e4e; }
    .kpi-v.acc { color: #a63a17; }
    table {
      width: 100%;
      border-collapse: collapse;
      margin-bottom: 20px;
    }
    thead { display: table-header-group; }
    tr { page-break-inside: avoid; break-inside: avoid; }
    th {
      background: #1a1918;
      color: #faf9f5;
      text-align: left;
      padding: 8px 8px;
      font-size: 9.5px;
      text-transform: uppercase;
      letter-spacing: 0.05em;
    }
    td {
      padding: 7px 8px;
      border-bottom: 1px solid #e6e2d8;
      font-size: 10.5px;
    }
    tbody tr:nth-child(even) td { background: #faf9f5; }
    .mono { font-family: monospace; font-size: 10px; }
    .muted { color: #6f6a63; }
    .num { text-align: right; font-family: monospace; white-space: nowrap; }
    .credit { color: #2f6e4e; }
    .bold { font-weight: 700; }
    .cat {
      display: inline-block;
      font-family: monospace;
      font-size: 9px;
      padding: 1px 6px;
      border-radius: 999px;
      background: #f4f1ea;
      border: 1px solid #d6d1c4;
      color: #57534e;
    }
    .signoff {
      page-break-inside: avoid;
      break-inside: avoid;
      background: #faf9f5;
      border: 1px solid #d6d1c4;
      border-left: 3px solid #c2461f;
      border-radius: 8px;
      padding: 14px 16px;
      display: grid;
      grid-template-columns: 1.5fr 1fr;
      gap: 16px;
    }
    .signoff h2 { font-size: 12px; margin-bottom: 4px; }
    .signoff p { font-size: 10.5px; color: #57534e; }
    .sig-line {
      margin-top: 22px;
      border-top: 1px solid #141413;
      padding-top: 4px;
      font-family: monospace;
      font-size: 9.5px;
      color: #57534e;
    }
  </style>
</head>
<body>
  <div class="header">
    <div>
      <h1>Q4 2026 General Ledger Statement</h1>
      <div class="sub">Operating Treasury Account #0049-8821 · Repeating &lt;thead&gt; &amp; Running Page Headers/Footers</div>
    </div>
    <div class="period">2026-10-01 → 2026-12-31</div>
  </div>

  <div class="kpi-grid">
    <div class="kpi"><div class="kpi-k">Opening Balance</div><div class="kpi-v">$1,427,000.00</div></div>
    <div class="kpi"><div class="kpi-k">Total Credits</div><div class="kpi-v pos">+$881,390.00</div></div>
    <div class="kpi"><div class="kpi-k">Total Debits</div><div class="kpi-v acc">-$800,065.40</div></div>
    <div class="kpi"><div class="kpi-k">Closing Balance</div><div class="kpi-v">$1,508,324.60</div></div>
  </div>

  <table>
    <thead>
      <tr>
        <th style="width:12%">Date</th>
        <th style="width:10%">Entry</th>
        <th style="width:33%">Description</th>
        <th style="width:11%">Category</th>
        <th class="num" style="width:11%">Debit</th>
        <th class="num" style="width:11%">Credit</th>
        <th class="num" style="width:12%">Balance</th>
      </tr>
    </thead>
    <tbody>
${buildLedgerRows()}
    </tbody>
  </table>

  <div class="signoff">
    <div>
      <h2>Reconciliation Attestation</h2>
      <p>All 30 Q4 journal entries have been reconciled against bank settlement statements. Notice how the table header automatically repeats on page 2 while this sign-off block stays intact via <code>page-break-inside: avoid</code>.</p>
    </div>
    <div>
      <div class="sig-line">Controller Sign-Off · ISO 19005 Ready</div>
    </div>
  </div>
</body>
</html>`,
  },

  rtl: {
    name: "Multilingual & Arabic RTL Receipt",
    filename: "lambda-pdf-rtl-receipt.pdf",
    options: {
      format: "A5",
      landscape: false,
      printBackground: true,
      scale: 1.0,
      margin: { top: "10mm", right: "10mm", bottom: "10mm", left: "10mm" },
      displayHeaderFooter: false,
      headerTemplate: DEFAULT_HEADER_TEMPLATE,
      footerTemplate: DEFAULT_FOOTER_TEMPLATE,
      tagged: true,
      pdfA: false,
    },
    html: `<!doctype html>
<html lang="ar">
<head>
  <meta charset="utf-8">
  <title>Multilingual &amp; Arabic RTL Receipt</title>
  <link rel="stylesheet" href="https://fonts.googleapis.com/css2?family=Noto+Sans+Arabic:wght@400;700&display=swap">
  <style>
    * { box-sizing: border-box; margin: 0; padding: 0; }
    body {
      font-family: "Noto Sans Arabic", "Inter", sans-serif;
      color: #141413;
      background: #ffffff;
      font-size: 12px;
      line-height: 1.55;
    }
    .receipt {
      border: 1px solid #d6d1c4;
      border-radius: 10px;
      overflow: hidden;
    }
    .head {
      background: #1a1918;
      color: #faf9f5;
      padding: 18px 20px;
      display: flex;
      justify-content: space-between;
      align-items: center;
    }
    .head-rtl { text-align: right; }
    .head h1 { font-size: 18px; font-weight: 700; color: #faf9f5; }
    .head p { font-size: 10.5px; color: #d6d1c4; margin-top: 2px; }
    .badge {
      font-family: monospace;
      font-size: 10px;
      background: #c2461f;
      color: #fff;
      padding: 4px 9px;
      border-radius: 999px;
    }
    .body { padding: 18px 20px; }
    .rtl-box {
      direction: rtl;
      text-align: right;
      background: #faf9f5;
      border: 1px solid #e6e2d8;
      border-right: 3px solid #c2461f;
      border-radius: 8px;
      padding: 12px 14px;
      margin-bottom: 16px;
    }
    .rtl-title { font-weight: 700; font-size: 13.5px; margin-bottom: 4px; }
    .rtl-meta { font-size: 11px; color: #57534e; }
    table {
      width: 100%;
      border-collapse: collapse;
      margin-bottom: 16px;
      direction: rtl;
    }
    th {
      background: #f4f1ea;
      font-size: 10.5px;
      padding: 7px 8px;
      border-bottom: 1px solid #d6d1c4;
      text-align: right;
      color: #57534e;
    }
    td {
      padding: 8px;
      border-bottom: 1px solid #ece8de;
      font-size: 11.5px;
      text-align: right;
    }
    .ltr { direction: ltr; unicode-bidi: embed; font-family: monospace; }
    .total-bar {
      direction: rtl;
      display: flex;
      justify-content: space-between;
      align-items: center;
      background: #fbeee7;
      border: 1px solid #efb49b;
      border-radius: 8px;
      padding: 10px 14px;
      margin-bottom: 16px;
      font-weight: 700;
      color: #a63a17;
    }
    .unicode-card {
      border-top: 1px dashed #d6d1c4;
      padding-top: 12px;
    }
    .unicode-head {
      font-family: monospace;
      font-size: 9.5px;
      text-transform: uppercase;
      letter-spacing: 0.08em;
      color: #6f6a63;
      margin-bottom: 8px;
    }
    .lang-grid {
      display: grid;
      grid-template-columns: 1fr 1fr;
      gap: 8px;
      font-size: 10.5px;
    }
    .lang-item {
      background: #faf9f5;
      border: 1px solid #e6e2d8;
      border-radius: 6px;
      padding: 7px 9px;
    }
    .lang-item strong { display: block; font-size: 9.5px; color: #a63a17; margin-bottom: 1px; }
    .note {
      margin-top: 12px;
      font-size: 9.5px;
      color: #6f6a63;
      line-height: 1.45;
    }
  </style>
</head>
<body>
  <div class="receipt">
    <div class="head">
      <span class="badge">HarfBuzz + BiDi</span>
      <div class="head-rtl" dir="rtl">
        <h1>إيصال ضريبي مبسّط</h1>
        <p>متجر الأطلس للتقنية · Dubai DIFC</p>
      </div>
    </div>

    <div class="body">
      <div class="rtl-box" dir="rtl">
        <div class="rtl-title">فاتورة رقم <span class="ltr">INV-AE-9042</span> · تاريخ الإصدار <span class="ltr">2026-12-20</span></div>
        <div class="rtl-meta">العميل: شركة الأفق السحابي (Horizon Cloud LLC) · الرقم الضريبي: <span class="ltr">TRN 100492817200003</span></div>
      </div>

      <table dir="rtl">
        <thead>
          <tr>
            <th>الصنف والوصف</th>
            <th>الرمز</th>
            <th>السعر</th>
          </tr>
        </thead>
        <tbody>
          <tr>
            <td>محرك تحويل PDF سحابي — باقة الشركات</td>
            <td class="ltr">SKU-LP-01</td>
            <td class="ltr">AED 1,200.00</td>
          </tr>
          <tr>
            <td>تشكيل النصوص العربية والخطوط المتغيرة WOFF2</td>
            <td class="ltr">SKU-HB-02</td>
            <td class="ltr">AED 450.00</td>
          </tr>
          <tr>
            <td>ضريبة القيمة المضافة (VAT 5%)</td>
            <td class="ltr">TAX-5%</td>
            <td class="ltr">AED 82.50</td>
          </tr>
        </tbody>
      </table>

      <div class="total-bar" dir="rtl">
        <span>الإجمالي المستحق (شامل الضريبة)</span>
        <span class="ltr">AED 1,732.50 · $471.75</span>
      </div>

      <div class="unicode-card">
        <div class="unicode-head">Built-In Embedded Sans Coverage (Zero External Fonts)</div>
        <div class="lang-grid">
          <div class="lang-item">
            <strong>Greek · Ελληνικά</strong>
            Απόδειξη πληρωμής · €435,20
          </div>
          <div class="lang-item">
            <strong>Cyrillic · Кириллица</strong>
            Квитанция об оплате · ₽42 800
          </div>
          <div class="lang-item">
            <strong>European Latin</strong>
            Reçu confirmé · São Paulo · Łódź · Zürich
          </div>
          <div class="lang-item">
            <strong>RTL Mirroring (dir="rtl")</strong>
            <div dir="rtl">ORDER #9042 · EUR €435.20 · OK ✓</div>
          </div>
        </div>
        <p class="note">
          Embedded Open Sans covers Latin, Greek &amp; Cyrillic out of the box. When online, this playground fetches <code>Noto Sans Arabic</code> WOFF2 from Google Fonts and shapes Arabic ligatures via pure-Rust HarfBuzz (<code>rustybuzz</code>) + UAX #9 BiDi.
        </p>
      </div>
    </div>
  </div>
</body>
</html>`,
  },

  charts: {
    name: "SVG & Charts Executive Summary",
    filename: "lambda-pdf-charts-report.pdf",
    options: {
      format: "A4",
      landscape: false,
      printBackground: true,
      scale: 1.0,
      margin: { top: "10mm", right: "10mm", bottom: "10mm", left: "10mm" },
      displayHeaderFooter: false,
      headerTemplate: DEFAULT_HEADER_TEMPLATE,
      footerTemplate: DEFAULT_FOOTER_TEMPLATE,
      tagged: true,
      pdfA: false,
    },
    html: `<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <title>Q4 Serverless Infrastructure Executive Summary</title>
  <style>
    * { box-sizing: border-box; margin: 0; padding: 0; }
    body {
      font-family: "Inter", -apple-system, sans-serif;
      color: #141413;
      background: #ffffff;
      font-size: 12px;
      line-height: 1.5;
    }
    .header {
      display: flex;
      justify-content: space-between;
      align-items: flex-start;
      padding-bottom: 16px;
      border-bottom: 2px solid #141413;
      margin-bottom: 18px;
    }
    .kicker {
      font-family: monospace;
      font-size: 10px;
      text-transform: uppercase;
      letter-spacing: 0.08em;
      color: #a63a17;
      margin-bottom: 4px;
    }
    h1 {
      font-family: Georgia, serif;
      font-size: 26px;
      font-weight: 400;
      letter-spacing: -0.02em;
      line-height: 1.1;
    }
    .date-pill {
      font-family: monospace;
      font-size: 10.5px;
      padding: 5px 10px;
      border-radius: 999px;
      background: #fbeee7;
      border: 1px solid #efb49b;
      color: #a63a17;
      font-weight: 600;
    }
    .cards {
      display: grid;
      grid-template-columns: repeat(4, 1fr);
      gap: 10px;
      margin-bottom: 18px;
    }
    .card {
      background: #faf9f5;
      border: 1px solid #e6e2d8;
      border-radius: 8px;
      padding: 12px 13px;
    }
    .card-k { font-size: 10px; color: #6f6a63; text-transform: uppercase; letter-spacing: 0.05em; }
    .card-v { font-family: Georgia, serif; font-size: 22px; color: #141413; margin-top: 4px; line-height: 1.1; }
    .card-v.win { color: #a63a17; }
    .card-d { font-family: monospace; font-size: 10px; color: #2f6e4e; margin-top: 4px; }
    .chart-box {
      border: 1px solid #d6d1c4;
      border-radius: 10px;
      padding: 16px 18px;
      margin-bottom: 16px;
      background: #ffffff;
    }
    .chart-head {
      display: flex;
      justify-content: space-between;
      align-items: baseline;
      margin-bottom: 12px;
    }
    .chart-title { font-weight: 700; font-size: 13px; }
    .chart-sub { font-family: monospace; font-size: 10px; color: #6f6a63; }
    .two-col {
      display: grid;
      grid-template-columns: 1.35fr 0.65fr;
      gap: 14px;
    }
    .callout {
      background: #faf9f5;
      border: 1px solid #e6e2d8;
      border-left: 3px solid #c2461f;
      border-radius: 8px;
      padding: 12px 14px;
      font-size: 11.5px;
      color: #3f3c38;
    }
    .callout strong { color: #141413; }
  </style>
</head>
<body>
  <div class="header">
    <div>
      <div class="kicker">Executive Telemetry Brief · Native Vector SVG</div>
      <h1>Serverless PDF Fleet Performance — Q4 2026</h1>
    </div>
    <span class="date-pill">Skia Vector Output</span>
  </div>

  <div class="cards">
    <div class="card">
      <div class="card-k">Warm p50 Latency</div>
      <div class="card-v win">20.4 ms</div>
      <div class="card-d">4.7× faster vs Chromium</div>
    </div>
    <div class="card">
      <div class="card-k">Peak Lambda PSS</div>
      <div class="card-v">92.1 MB</div>
      <div class="card-d">Fits 128 MB tier</div>
    </div>
    <div class="card">
      <div class="card-k">Cost / 1M PDFs</div>
      <div class="card-v win">$0.28</div>
      <div class="card-d">-91.0% vs Puppeteer</div>
    </div>
    <div class="card">
      <div class="card-k">CF Workers Upload</div>
      <div class="card-v">2.44 MiB</div>
      <div class="card-d">571 KB Free headroom</div>
    </div>
  </div>

  <div class="chart-box">
    <div class="chart-head">
      <div class="chart-title">Warm Render Latency by Complexity Tier (ms, lower is better)</div>
      <div class="chart-sub">Vermilion: @pdfs/lambda-pdf · Slate: Puppeteer Chromium</div>
    </div>
    <svg width="680" height="210" viewBox="0 0 680 210" xmlns="http://www.w3.org/2000/svg">
      <!-- Gridlines -->
      <g stroke="#e6e2d8" stroke-width="1">
        <line x1="60" y1="20" x2="660" y2="20"/>
        <line x1="60" y1="60" x2="660" y2="60"/>
        <line x1="60" y1="100" x2="660" y2="100"/>
        <line x1="60" y1="140" x2="660" y2="140"/>
        <line x1="60" y1="180" x2="660" y2="180" stroke="#141413"/>
      </g>
      <!-- Y-Axis Labels -->
      <g font-family="monospace" font-size="10" fill="#6f6a63" text-anchor="end">
        <text x="52" y="24">120ms</text>
        <text x="52" y="64">90ms</text>
        <text x="52" y="104">60ms</text>
        <text x="52" y="144">30ms</text>
        <text x="52" y="184">0ms</text>
      </g>
      <!-- Tier 1: Label (14ms vs 53ms) -->
      <rect x="85" y="161" width="26" height="19" rx="3" fill="#c2461f"/>
      <rect x="115" y="109" width="26" height="71" rx="3" fill="#64748b"/>
      <text x="113" y="198" font-family="sans-serif" font-size="10" fill="#141413" text-anchor="middle">T1 Label</text>
      <!-- Tier 2: Invoice (20ms vs 96ms) -->
      <rect x="185" y="153" width="26" height="27" rx="3" fill="#c2461f"/>
      <rect x="215" y="52" width="26" height="128" rx="3" fill="#64748b"/>
      <text x="213" y="198" font-family="sans-serif" font-size="10" fill="#141413" text-anchor="middle">T2 Invoice</text>
      <!-- Tier 3: Resume (24ms vs 92ms) -->
      <rect x="285" y="148" width="26" height="32" rx="3" fill="#c2461f"/>
      <rect x="315" y="57" width="26" height="123" rx="3" fill="#64748b"/>
      <text x="313" y="198" font-family="sans-serif" font-size="10" fill="#141413" text-anchor="middle">T3 Resume</text>
      <!-- Tier 4: Catalog (31ms vs 108ms) -->
      <rect x="385" y="139" width="26" height="41" rx="3" fill="#c2461f"/>
      <rect x="415" y="36" width="26" height="144" rx="3" fill="#64748b"/>
      <text x="413" y="198" font-family="sans-serif" font-size="10" fill="#141413" text-anchor="middle">T4 Catalog</text>
      <!-- Tier 5: Ledger (38ms vs 114ms) -->
      <rect x="485" y="129" width="26" height="51" rx="3" fill="#c2461f"/>
      <rect x="515" y="28" width="26" height="152" rx="3" fill="#64748b"/>
      <text x="513" y="198" font-family="sans-serif" font-size="10" fill="#141413" text-anchor="middle">T5 Ledger</text>
      <!-- Tier 6: Report (44ms vs 118ms) -->
      <rect x="585" y="121" width="26" height="59" rx="3" fill="#c2461f"/>
      <rect x="615" y="23" width="26" height="157" rx="3" fill="#64748b"/>
      <text x="613" y="198" font-family="sans-serif" font-size="10" fill="#141413" text-anchor="middle">T6 Report</text>
    </svg>
  </div>

  <div class="two-col">
    <div class="chart-box" style="margin-bottom:0;">
      <div class="chart-head">
        <div class="chart-title">Monthly PDF Volume Trend (Millions)</div>
        <div class="chart-sub">Q1 → Q4 2026</div>
      </div>
      <svg width="400" height="145" viewBox="0 0 400 145" xmlns="http://www.w3.org/2000/svg">
        <defs>
          <linearGradient id="areaGrad" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stop-color="#c2461f" stop-opacity="0.28"/>
            <stop offset="100%" stop-color="#c2461f" stop-opacity="0.02"/>
          </linearGradient>
        </defs>
        <line x1="36" y1="25" x2="385" y2="25" stroke="#ece8de"/>
        <line x1="36" y1="65" x2="385" y2="65" stroke="#ece8de"/>
        <line x1="36" y1="105" x2="385" y2="105" stroke="#141413"/>
        <polygon points="48,96 112,86 176,74 240,56 304,40 368,22 368,105 48,105" fill="url(#areaGrad)"/>
        <polyline points="48,96 112,86 176,74 240,56 304,40 368,22" fill="none" stroke="#c2461f" stroke-width="2.5"/>
        <circle cx="48" cy="96" r="3.5" fill="#c2461f"/>
        <circle cx="112" cy="86" r="3.5" fill="#c2461f"/>
        <circle cx="176" cy="74" r="3.5" fill="#c2461f"/>
        <circle cx="240" cy="56" r="3.5" fill="#c2461f"/>
        <circle cx="304" cy="40" r="3.5" fill="#c2461f"/>
        <circle cx="368" cy="22" r="4.5" fill="#141413"/>
        <g font-family="monospace" font-size="9.5" fill="#6f6a63" text-anchor="middle">
          <text x="48" y="124">Jul</text><text x="112" y="124">Aug</text><text x="176" y="124">Sep</text>
          <text x="240" y="124">Oct</text><text x="304" y="124">Nov</text><text x="368" y="124">Dec</text>
        </g>
        <text x="368" y="14" font-family="monospace" font-size="10" font-weight="700" fill="#a63a17" text-anchor="end">42.4M</text>
      </svg>
    </div>

    <div class="chart-box" style="margin-bottom:0;text-align:center;">
      <div class="chart-head" style="justify-content:center;">
        <div class="chart-title">Cost Saved</div>
      </div>
      <svg width="140" height="140" viewBox="0 0 140 140" xmlns="http://www.w3.org/2000/svg" style="margin:0 auto;">
        <circle cx="70" cy="70" r="52" fill="none" stroke="#ece8de" stroke-width="14"/>
        <circle cx="70" cy="70" r="52" fill="none" stroke="#c2461f" stroke-width="14" stroke-dasharray="297 327" transform="rotate(-90 70 70)"/>
        <text x="70" y="68" font-family="Georgia, serif" font-size="22" fill="#141413" text-anchor="middle">91.0%</text>
        <text x="70" y="85" font-family="monospace" font-size="9" fill="#6f6a63" text-anchor="middle">LESS COMPUTE</text>
      </svg>
    </div>
  </div>

  <div class="callout" style="margin-top:16px;">
    <strong>Infinite Vector Sharpness:</strong> Every bar, gridline, gradient fill, and donut arc above is emitted as native PDF vector paths by Skia—zoom to 1600% with zero raster pixelation.
  </div>
</body>
</html>`,
  },
};

/* -------------------------------------------------------------------------- */
/* Wasm Engine Lifecycle & Memory-Safe Render Bridge                          */
/* -------------------------------------------------------------------------- */

let compiledWasmModulePromise = null;
let wasmInstancePromise = null;
let needsFreshInstance = false;

function setEngineStatus(state, text) {
  const dot = document.getElementById("engine-dot");
  const label = document.getElementById("engine-status-text");
  if (dot) dot.dataset.state = state;
  if (label) label.textContent = text;
}

function setOverlay(visible, title, sub, meta, pct) {
  const overlay = document.getElementById("loading-overlay");
  if (!overlay) return;
  overlay.hidden = !visible;
  if (!visible) return;
  if (title) document.getElementById("overlay-title").textContent = title;
  if (sub) document.getElementById("overlay-sub").textContent = sub;
  if (meta) document.getElementById("overlay-meta").textContent = meta;
  if (typeof pct === "number") {
    document.getElementById("overlay-progress").style.width = `${Math.max(8, Math.min(100, pct))}%`;
  }
}

async function compileWasmModule() {
  if (!compiledWasmModulePromise) {
    compiledWasmModulePromise = (async () => {
      const t0 = performance.now();
      setOverlay(
        true,
        "Loading Skia WebAssembly",
        "Fetching the compiled Rust + Google Skia engine (~2.8 MB gzipped). Cached in memory for instant ~15–25 ms subsequent renders.",
        "Downloading ./wasm/lambda_pdf_wasm.wasm…",
        28,
      );
      setEngineStatus("loading", "Downloading Skia Wasm…");

      const response = await fetch(WASM_URL, { credentials: "same-origin" });
      if (!response.ok) {
        throw new Error(`Failed to fetch ${WASM_URL}: HTTP ${response.status}`);
      }

      setOverlay(
        true,
        "Compiling WebAssembly",
        "Compiling Skia + HarfBuzz + Taffy Wasm module on the browser background thread.",
        "WebAssembly.compileStreaming…",
        72,
      );
      setEngineStatus("loading", "Compiling Wasm…");

      const contentType = response.headers.get("content-type") || "";
      let mod;
      if (
        typeof WebAssembly.compileStreaming === "function" &&
        contentType.includes("application/wasm")
      ) {
        mod = await WebAssembly.compileStreaming(response);
      } else {
        const bytes = await response.arrayBuffer();
        mod = await WebAssembly.compile(bytes);
      }

      const initMs = Math.round(performance.now() - t0);
      setOverlay(
        true,
        "Rendering First Preview",
        "Instantiating Skia Wasm heap and rendering the active preset.",
        `Compiled in ${initMs} ms`,
        92,
      );
      return mod;
    })().catch((err) => {
      compiledWasmModulePromise = null;
      throw err;
    });
  }
  return compiledWasmModulePromise;
}

async function getWasmModule() {
  if (!wasmInstancePromise || needsFreshInstance) {
    const forceFresh = needsFreshInstance;
    needsFreshInstance = false;
    wasmInstancePromise = (async () => {
      const compiled = await compileWasmModule();
      return await instantiateFromModule(compiled, forceFresh);
    })().catch((err) => {
      wasmInstancePromise = null;
      throw err;
    });
  }
  return wasmInstancePromise;
}

async function renderPdfWasm(request) {
  const mod = await getWasmModule();
  const requestJson = JSON.stringify(request);
  const reqBytes = textEncoder.encode(requestJson);
  const reqLen = reqBytes.byteLength;
  let reqPtr = 0;

  try {
    reqPtr = mod._lambda_pdf_alloc(reqLen);
    if (reqPtr === 0 && reqLen > 0) {
      throw new Error(`Failed to allocate ${reqLen} bytes in Wasm linear memory.`);
    }

    // Re-read mod.HEAPU8 after _lambda_pdf_alloc in case memory grew.
    if (reqLen > 0) {
      mod.HEAPU8.set(reqBytes, reqPtr);
    }

    const status = mod._lambda_pdf_render(reqPtr, reqLen);

    // CRITICAL: Re-read mod.HEAPU8 AFTER _lambda_pdf_render because Wasm
    // memory growth detaches any previously cached ArrayBuffer views.
    if (status !== 0) {
      const errPtr = mod._lambda_pdf_error_ptr();
      const errLen = mod._lambda_pdf_error_len();
      let message = `PDF rendering failed with Wasm error code ${status}.`;
      if (errPtr !== 0 && errLen > 0) {
        const errSlice = mod.HEAPU8.slice(errPtr, errPtr + errLen);
        const decoded = textDecoder.decode(errSlice).trim();
        if (decoded.length > 0) {
          message = decoded;
        }
      }
      throw new Error(message);
    }

    const outPtr = mod._lambda_pdf_result_ptr();
    const outLen = mod._lambda_pdf_result_len();
    if (outPtr === 0 || outLen === 0) {
      return new Uint8Array(0);
    }
    return mod.HEAPU8.slice(outPtr, outPtr + outLen);
  } catch (err) {
    if (err instanceof WebAssembly.RuntimeError) {
      wasmInstancePromise = null;
      needsFreshInstance = true;
    }
    throw err;
  } finally {
    if (wasmInstancePromise !== null) {
      if (reqPtr !== 0) {
        mod._lambda_pdf_dealloc(reqPtr, reqLen);
      }
      mod._lambda_pdf_clear();
    }
  }
}

/* -------------------------------------------------------------------------- */
/* Optional Cached Google Fonts WOFF2 Loader (for Arabic/Custom Webfonts)     */
/* -------------------------------------------------------------------------- */

const googleFontsCssCache = new Map();
const fontBytesCache = new Map();

function bytesToBase64(bytes) {
  let binary = "";
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunk));
  }
  return btoa(binary);
}

function parseUnicodeRanges(raw) {
  if (!raw) return [];
  const ranges = [];
  for (const token of raw.split(",")) {
    const m = /U\+([0-9A-Fa-f?]+)(?:-([0-9A-Fa-f]+))?/.exec(token.trim());
    if (!m) continue;
    if (m[1].includes("?")) {
      const start = parseInt(m[1].replace(/\?/g, "0"), 16);
      const end = parseInt(m[1].replace(/\?/g, "F"), 16);
      if (Number.isFinite(start) && Number.isFinite(end)) ranges.push([start, end]);
    } else {
      const start = parseInt(m[1], 16);
      const end = m[2] ? parseInt(m[2], 16) : start;
      if (Number.isFinite(start) && Number.isFinite(end)) ranges.push([start, end]);
    }
  }
  return ranges;
}

function htmlUsesAnyRange(html, ranges) {
  if (!ranges || ranges.length === 0) return true;
  for (let i = 0; i < html.length; i++) {
    const cp = html.codePointAt(i);
    if (cp > 0xffff) i++;
    for (const [lo, hi] of ranges) {
      if (cp >= lo && cp <= hi) return true;
    }
  }
  return false;
}

async function fetchWithTimeout(url, ms = 2500) {
  const controller = new AbortController();
  const id = setTimeout(() => controller.abort(), ms);
  try {
    return await fetch(url, { signal: controller.signal });
  } finally {
    clearTimeout(id);
  }
}

async function collectGoogleFonts(html) {
  const linkRe = /<link\b[^>]*href=["'](https:\/\/fonts\.googleapis\.com\/css2?\?[^"']+)["'][^>]*>/gi;
  const urls = new Set();
  let m;
  while ((m = linkRe.exec(html)) !== null) {
    urls.add(m[1].replaceAll("&amp;", "&"));
  }
  if (urls.size === 0) return [];

  const faces = [];
  for (const cssUrl of urls) {
    let css = googleFontsCssCache.get(cssUrl);
    if (css === undefined) {
      try {
        const res = await fetchWithTimeout(cssUrl, 2500);
        css = res.ok ? await res.text() : "";
      } catch {
        css = "";
      }
      googleFontsCssCache.set(cssUrl, css);
    }
    if (!css) continue;

    const blockRe = /@font-face\s*\{([^}]+)\}/gi;
    let bm;
    while ((bm = blockRe.exec(css)) !== null) {
      const body = bm[1];
      const fam = /font-family\s*:\s*['"]?([^;'"]+)['"]?/i.exec(body)?.[1]?.trim();
      const srcUrl = /src\s*:[^;]*url\(\s*['"]?(https:\/\/fonts\.gstatic\.com\/[^'")\s]+)['"]?\s*\)/i.exec(body)?.[1];
      if (!fam || !srcUrl) continue;

      const weightRaw = /font-weight\s*:\s*([^;]+)/i.exec(body)?.[1]?.trim() || "400";
      const weightParts = weightRaw.split(/\s+/).map((w) => Number(w)).filter(Number.isFinite);
      const weight = weightParts[0] || 400;
      const weightMax = weightParts[1];
      const italic = /font-style\s*:\s*italic/i.test(body);
      const rangeRaw = /unicode-range\s*:\s*([^;]+)/i.exec(body)?.[1]?.trim();
      const unicodeRanges = parseUnicodeRanges(rangeRaw);

      if (!htmlUsesAnyRange(html, unicodeRanges)) continue;

      let base64 = fontBytesCache.get(srcUrl);
      if (base64 === undefined) {
        try {
          const fres = await fetchWithTimeout(srcUrl, 2500);
          if (fres.ok) {
            const buf = new Uint8Array(await fres.arrayBuffer());
            base64 = bytesToBase64(buf);
          } else {
            base64 = "";
          }
        } catch {
          base64 = "";
        }
        fontBytesCache.set(srcUrl, base64);
      }
      if (!base64) continue;

      faces.push({
        family: fam,
        weight,
        ...(weightMax ? { weightMax } : {}),
        italic,
        base64,
        ...(unicodeRanges.length ? { unicodeRanges } : {}),
      });
    }
  }
  return faces;
}

/* -------------------------------------------------------------------------- */
/* Option Parsing & Payload Construction                                      */
/* -------------------------------------------------------------------------- */

function parseCssLengthToPx(value, fallbackPx = 0) {
  const trimmed = String(value ?? "").trim();
  if (!trimmed) return fallbackPx;
  const match = CSS_LENGTH_RE.exec(trimmed);
  if (!match) {
    throw new Error(`Invalid CSS length "${value}" (use px, mm, cm, in, pt, or pc).`);
  }
  const num = Number(match[1]);
  if (!Number.isFinite(num) || num < 0) {
    throw new Error(`CSS length "${value}" must be a non-negative number.`);
  }
  const unit = match[2].toLowerCase();
  if (!Object.hasOwn(UNIT_TO_PX, unit)) {
    throw new Error(`Unsupported length unit "${match[2]}" in "${value}".`);
  }
  return num * UNIT_TO_PX[unit];
}

function readUiOptions() {
  const format = document.getElementById("opt-format").value;
  const landscape = document.querySelector('.pg-seg-opt[data-orientation="landscape"]')?.getAttribute("aria-checked") === "true";
  const width = document.getElementById("opt-width").value.trim() || "100mm";
  const height = document.getElementById("opt-height").value.trim() || "150mm";
  const scale = Number(document.getElementById("opt-scale").value) || 1.0;
  const margin = {
    top: document.getElementById("opt-margin-top").value.trim() || "0mm",
    right: document.getElementById("opt-margin-right").value.trim() || "0mm",
    bottom: document.getElementById("opt-margin-bottom").value.trim() || "0mm",
    left: document.getElementById("opt-margin-left").value.trim() || "0mm",
  };
  const printBackground = document.getElementById("opt-print-bg").checked;
  const displayHeaderFooter = document.getElementById("opt-header-footer").checked;
  const headerTemplate = document.getElementById("opt-header-template").value;
  const footerTemplate = document.getElementById("opt-footer-template").value;
  const tagged = document.getElementById("opt-tagged").checked;
  const pdfA = document.getElementById("opt-pdfa").checked;

  return {
    format,
    width,
    height,
    landscape,
    scale,
    margin,
    printBackground,
    displayHeaderFooter,
    headerTemplate,
    footerTemplate,
    tagged,
    pdfA,
  };
}

function buildRenderRequest(html, opts, customFonts) {
  let widthPx;
  let heightPx;
  if (opts.format === "Custom") {
    widthPx = parseCssLengthToPx(opts.width);
    heightPx = parseCssLengthToPx(opts.height);
  } else {
    const key = opts.format.toLowerCase();
    const dims = PAPER_FORMATS_INCHES[key] || PAPER_FORMATS_INCHES.a4;
    widthPx = dims.width * CSS_DPI;
    heightPx = dims.height * CSS_DPI;
  }

  if (widthPx <= 0 || heightPx <= 0) {
    throw new Error("Paper width and height must be positive.");
  }

  if (opts.landscape) {
    const tmp = widthPx;
    widthPx = heightPx;
    heightPx = tmp;
  }

  const marginTopPx = parseCssLengthToPx(opts.margin.top, 0);
  const marginRightPx = parseCssLengthToPx(opts.margin.right, 0);
  const marginBottomPx = parseCssLengthToPx(opts.margin.bottom, 0);
  const marginLeftPx = parseCssLengthToPx(opts.margin.left, 0);

  const metadata = {};
  if (opts.tagged) {
    metadata.pdfua = true;
  }
  if (opts.pdfA) {
    metadata.pdfa = "3b";
  }
  const hasMetadata = Object.keys(metadata).length > 0;

  return {
    html,
    widthPx,
    heightPx,
    scale: Math.min(2.0, Math.max(0.1, opts.scale)),
    marginTopPx,
    marginRightPx,
    marginBottomPx,
    marginLeftPx,
    printBackground: opts.printBackground,
    omitBackground: false,
    preferCssPageSize: false,
    landscape: opts.landscape,
    hasExplicitSize: true,
    pageRanges: "",
    displayHeaderFooter: opts.displayHeaderFooter,
    headerTemplate: opts.displayHeaderFooter ? opts.headerTemplate : "",
    footerTemplate: opts.displayHeaderFooter ? opts.footerTemplate : "",
    tagged: opts.tagged,
    outline: false,
    mediaType: "print",
    mediaFeatures: [],
    viewportWidthPx: 800,
    viewportHeightPx: 600,
    url: "https://luis-silva.me/lambda-pdf/playground.html",
    dateStr: new Date().toLocaleDateString("en-US"),
    extraCss: [],
    images: {},
    customFonts,
    ...(hasMetadata ? { metadata } : {}),
  };
}

/* -------------------------------------------------------------------------- */
/* Drop-In Code Snippet Generator                                             */
/* -------------------------------------------------------------------------- */

function formatPdfOptionsLiteral(opts, indent = "  ") {
  const lines = [];
  if (opts.format === "Custom") {
    lines.push(`${indent}width: ${JSON.stringify(opts.width)},`);
    lines.push(`${indent}height: ${JSON.stringify(opts.height)},`);
  } else {
    lines.push(`${indent}format: ${JSON.stringify(opts.format)},`);
  }
  if (opts.landscape) {
    lines.push(`${indent}landscape: true,`);
  }
  lines.push(`${indent}printBackground: ${opts.printBackground},`);
  if (Math.abs(opts.scale - 1.0) > 0.001) {
    lines.push(`${indent}scale: ${Number(opts.scale.toFixed(2))},`);
  }
  lines.push(
    `${indent}margin: { top: ${JSON.stringify(opts.margin.top)}, right: ${JSON.stringify(opts.margin.right)}, bottom: ${JSON.stringify(opts.margin.bottom)}, left: ${JSON.stringify(opts.margin.left)} },`,
  );
  if (opts.displayHeaderFooter) {
    lines.push(`${indent}displayHeaderFooter: true,`);
    lines.push(`${indent}headerTemplate: ${JSON.stringify(opts.headerTemplate)},`);
    lines.push(`${indent}footerTemplate: ${JSON.stringify(opts.footerTemplate)},`);
  }
  lines.push(`${indent}tagged: ${opts.tagged},`);
  if (opts.tagged || opts.pdfA) {
    const metaParts = [];
    if (opts.tagged) metaParts.push("pdfua: true");
    if (opts.pdfA) metaParts.push('pdfa: "3b"');
    lines.push(`${indent}metadata: { ${metaParts.join(", ")} },`);
  }
  return `{\n${lines.join("\n")}\n${indent.slice(2)}}`;
}

function generateSnippet(tab, opts) {
  const optsBlock = formatPdfOptionsLiteral(opts, "    ");

  if (tab === "workers") {
    return {
      filename: "src/index.ts — Cloudflare Workers (Free Plan, 0 nodejs_compat)",
      code: `import wasm from "../node_modules/@pdfs/lambda-pdf/_wasm/lambda_pdf_wasm.wasm";
import { init, pdf } from "@pdfs/lambda-pdf/workers";

// Pre-compiled static Wasm module (< 2.8 MiB gzipped; 2.44 MiB with wasm-lite)
init(wasm);

export default {
  async fetch(): Promise<Response> {
    const html = \`<h1>Hello from Cloudflare Workers</h1>\`;
    const bytes = await pdf(html, ${optsBlock.replace(/\n  \}/, "\n    }")});

    return new Response(bytes, {
      headers: {
        "content-type": "application/pdf",
        "content-disposition": 'inline; filename="document.pdf"',
      },
    });
  },
};`,
    };
  }

  if (tab === "lambda") {
    return {
      filename: "handler.mjs — AWS Lambda (128 MB arm64 · 92.1 MB PSS)",
      code: `import { pdf } from "@pdfs/lambda-pdf";

export const handler = async (event) => {
  const html = event?.html ?? "<h1>Invoice #1042</h1>";
  const bytes = await pdf(html, ${optsBlock});

  return {
    statusCode: 200,
    isBase64Encoded: true,
    headers: {
      "content-type": "application/pdf",
      "content-disposition": 'inline; filename="document.pdf"',
    },
    body: Buffer.from(bytes).toString("base64"),
  };
};`,
    };
  }

  return {
    filename: "render.ts — Node.js 18+ / Deno 2 / Bun",
    code: `// Install: deno add jsr:@pdfs/lambda-pdf  (or: npx jsr add @pdfs/lambda-pdf)
import { pdf } from "@pdfs/lambda-pdf";
import { writeFile } from "node:fs/promises";

const html = \`<h1>Hello from @pdfs/lambda-pdf</h1>\`;
const bytes = await pdf(html, ${optsBlock});

await writeFile("output.pdf", bytes);
console.log(\`Wrote \${bytes.byteLength} bytes\`);`,
  };
}

/* -------------------------------------------------------------------------- */
/* Playground Controller & UI Wiring                                          */
/* -------------------------------------------------------------------------- */

const state = {
  activePreset: "invoice",
  blobUrl: null,
  lastBytes: null,
  renderSeq: 0,
  renderCount: 0,
  debounceTimer: null,
  activeCodeTab: "node",
  engineReady: false,
};

function updateEditorMeta() {
  const editor = document.getElementById("html-editor");
  const val = editor.value;
  const lines = val.length === 0 ? 0 : val.split("\n").length;
  const kb = (textEncoder.encode(val).byteLength / 1024).toFixed(1);
  document.getElementById("editor-meta").textContent = `${lines} lines · ${kb} KB`;
}

function updateOptionsSummary() {
  const opts = readUiOptions();
  const dimsEl = document.getElementById("opt-format-dims");
  if (opts.format === "Custom") {
    dimsEl.textContent = `${opts.width} × ${opts.height}`;
  } else {
    const info = PAPER_FORMATS_INCHES[opts.format.toLowerCase()];
    dimsEl.textContent = info ? info.label : opts.format;
  }

  document.getElementById("custom-size-row").hidden = opts.format !== "Custom";
  document.getElementById("hf-templates-box").hidden = !opts.displayHeaderFooter;
  document.getElementById("opt-scale-val").textContent = `${opts.scale.toFixed(2)}×`;

  const parts = [
    opts.format === "Custom" ? `${opts.width}×${opts.height}` : opts.format,
    opts.landscape ? "Landscape" : "Portrait",
    opts.margin.top,
  ];
  if (opts.printBackground) parts.push("printBackground");
  if (opts.displayHeaderFooter) parts.push("header/footer");
  if (opts.pdfA) parts.push("PDF/A-3b");
  document.getElementById("options-summary").textContent = parts.join(" · ");
}

function applyPreset(presetKey, shouldRender = true) {
  const preset = PRESETS[presetKey];
  if (!preset) return;
  state.activePreset = presetKey;

  for (const btn of document.querySelectorAll(".pg-preset-btn")) {
    btn.setAttribute("aria-pressed", String(btn.dataset.preset === presetKey));
  }

  const editor = document.getElementById("html-editor");
  editor.value = preset.html;

  const o = preset.options;
  document.getElementById("opt-format").value = o.format;
  if (o.width) document.getElementById("opt-width").value = o.width;
  if (o.height) document.getElementById("opt-height").value = o.height;

  for (const btn of document.querySelectorAll(".pg-seg-opt[data-orientation]")) {
    const isLand = btn.dataset.orientation === "landscape";
    btn.setAttribute("aria-checked", String(isLand === Boolean(o.landscape)));
  }

  document.getElementById("opt-scale").value = String(o.scale ?? 1.0);
  document.getElementById("opt-margin-top").value = o.margin.top;
  document.getElementById("opt-margin-right").value = o.margin.right;
  document.getElementById("opt-margin-bottom").value = o.margin.bottom;
  document.getElementById("opt-margin-left").value = o.margin.left;
  document.getElementById("opt-print-bg").checked = Boolean(o.printBackground);
  document.getElementById("opt-header-footer").checked = Boolean(o.displayHeaderFooter);
  document.getElementById("opt-header-template").value = o.headerTemplate ?? DEFAULT_HEADER_TEMPLATE;
  document.getElementById("opt-footer-template").value = o.footerTemplate ?? DEFAULT_FOOTER_TEMPLATE;
  document.getElementById("opt-tagged").checked = o.tagged !== false;
  document.getElementById("opt-pdfa").checked = Boolean(o.pdfA);

  updateEditorMeta();
  updateOptionsSummary();

  if (shouldRender) {
    void triggerRender();
  }
}

function showRenderError(msg) {
  const el = document.getElementById("render-error");
  if (!msg) {
    el.hidden = true;
    el.textContent = "";
  } else {
    el.hidden = false;
    el.textContent = msg;
  }
}

function updateDownloadFilename() {
  const preset = PRESETS[state.activePreset];
  return preset ? preset.filename : "lambda-pdf-playground.pdf";
}

async function triggerRender() {
  const seq = ++state.renderSeq;
  const renderBtn = document.getElementById("btn-render");
  renderBtn.disabled = true;
  showRenderError("");

  try {
    const html = document.getElementById("html-editor").value;
    const opts = readUiOptions();

    // Ensure Wasm module is ready before timing the pure Skia render.
    await getWasmModule();
    if (seq !== state.renderSeq) return;

    state.engineReady = true;
    setEngineStatus("ready", "Skia Wasm ready · 0 server calls");

    const customFonts = await collectGoogleFonts(html);
    if (seq !== state.renderSeq) return;

    const request = buildRenderRequest(html, opts, customFonts);

    const t0 = performance.now();
    const pdfBytes = await renderPdfWasm(request);
    const renderMs = performance.now() - t0;

    if (seq !== state.renderSeq) return;

    if (pdfBytes.byteLength < 8) {
      throw new Error("Renderer returned an empty PDF buffer.");
    }

    const headerStr = textDecoder.decode(pdfBytes.subarray(0, 8));
    if (!headerStr.startsWith("%PDF-")) {
      throw new Error(`Unexpected output header "${headerStr}" (expected %PDF-).`);
    }

    const blob = new Blob([pdfBytes], { type: "application/pdf" });
    const nextUrl = URL.createObjectURL(blob);
    const prevUrl = state.blobUrl;
    state.blobUrl = nextUrl;
    state.lastBytes = pdfBytes;
    state.renderCount++;

    const frame = document.getElementById("pdf-frame");
    frame.src = nextUrl;
    if (prevUrl) {
      // Delay revocation slightly so the iframe smoothly transitions.
      setTimeout(() => URL.revokeObjectURL(prevUrl), 4000);
    }

    const kb = (pdfBytes.byteLength / 1024).toFixed(1);
    document.getElementById("stat-time").textContent = `${renderMs.toFixed(1)} ms`;
    document.getElementById("stat-size").textContent = `${kb} KB`;

    const dlBtn = document.getElementById("btn-download");
    const openBtn = document.getElementById("btn-open-tab");
    const fbOpen = document.getElementById("fallback-open");
    const fbDl = document.getElementById("fallback-download");
    const fname = updateDownloadFilename();

    dlBtn.disabled = false;
    openBtn.disabled = false;
    fbOpen.href = nextUrl;
    fbDl.href = nextUrl;
    fbDl.download = fname;

    setOverlay(false);

    // Expose read-only diagnostics for automated verification & devtools inspection.
    globalThis.__LAMBDA_PDF_PLAYGROUND__ = {
      engineReady: true,
      activePreset: state.activePreset,
      renderCount: state.renderCount,
      lastRenderMs: Number(renderMs.toFixed(2)),
      lastByteLength: pdfBytes.byteLength,
      lastPdfHeader: headerStr,
      blobUrl: nextUrl,
    };
  } catch (err) {
    if (seq !== state.renderSeq) return;
    const message = err instanceof Error ? err.message : String(err);
    showRenderError(`Render error: ${message}`);
    setEngineStatus(state.engineReady ? "ready" : "error", state.engineReady ? "Skia Wasm ready · error in input" : "Engine load error");
    setOverlay(false);
    console.error("[lambda-pdf playground]", err);
  } finally {
    if (seq === state.renderSeq) {
      renderBtn.disabled = false;
    }
  }
}

function scheduleAutoRender() {
  const auto = document.getElementById("opt-auto-render");
  if (!auto || !auto.checked) return;
  if (state.debounceTimer !== null) {
    clearTimeout(state.debounceTimer);
  }
  state.debounceTimer = setTimeout(() => {
    state.debounceTimer = null;
    void triggerRender();
  }, 300);
}

/* -------------------------------------------------------------------------- */
/* Drop-In Code Modal                                                         */
/* -------------------------------------------------------------------------- */

function refreshCodeModal() {
  const opts = readUiOptions();
  const { filename, code } = generateSnippet(state.activeCodeTab, opts);
  document.getElementById("code-modal-filename").textContent = filename;
  document.getElementById("code-modal-pre").textContent = code;
  for (const tabBtn of document.querySelectorAll("[data-code-tab]")) {
    tabBtn.setAttribute("aria-selected", String(tabBtn.dataset.codeTab === state.activeCodeTab));
  }
}

function openCodeModal() {
  refreshCodeModal();
  const modal = document.getElementById("code-modal");
  modal.hidden = false;
  document.getElementById("code-modal-close").focus();
}

function closeCodeModal() {
  const modal = document.getElementById("code-modal");
  modal.hidden = true;
}

/* -------------------------------------------------------------------------- */
/* Event Listeners & Initialization                                           */
/* -------------------------------------------------------------------------- */

function initPlayground() {
  // Mobile nav toggle
  const navToggle = document.getElementById("nav-toggle");
  const navLinks = document.getElementById("primary-nav");
  if (navToggle && navLinks) {
    navToggle.addEventListener("click", () => {
      const open = navLinks.classList.toggle("open");
      navToggle.setAttribute("aria-expanded", String(open));
    });
  }

  // Preset buttons
  for (const btn of document.querySelectorAll(".pg-preset-btn")) {
    btn.addEventListener("click", () => {
      applyPreset(btn.dataset.preset, true);
    });
  }

  // Editor events: Tab indentation, Ctrl/Cmd+Enter, auto-render
  const editor = document.getElementById("html-editor");
  editor.addEventListener("input", () => {
    updateEditorMeta();
    scheduleAutoRender();
  });

  editor.addEventListener("keydown", (e) => {
    if ((e.metaKey || e.ctrlKey) && e.key === "Enter") {
      e.preventDefault();
      void triggerRender();
      return;
    }
    if (e.key === "Tab") {
      e.preventDefault();
      const start = editor.selectionStart;
      const end = editor.selectionEnd;
      const value = editor.value;
      if (e.shiftKey) {
        // Outdent current line by up to 2 spaces
        const lineStart = value.lastIndexOf("\n", start - 1) + 1;
        if (value.slice(lineStart, lineStart + 2) === "  ") {
          editor.value = value.slice(0, lineStart) + value.slice(lineStart + 2);
          editor.selectionStart = Math.max(lineStart, start - 2);
          editor.selectionEnd = Math.max(lineStart, end - 2);
        }
      } else {
        editor.value = `${value.slice(0, start)}  ${value.slice(end)}`;
        editor.selectionStart = editor.selectionEnd = start + 2;
      }
      updateEditorMeta();
      scheduleAutoRender();
    }
  });

  // Global Ctrl/Cmd+Enter shortcut inside options panel too
  document.addEventListener("keydown", (e) => {
    if ((e.metaKey || e.ctrlKey) && e.key === "Enter") {
      const modal = document.getElementById("code-modal");
      if (modal && !modal.hidden) return;
      e.preventDefault();
      void triggerRender();
    } else if (e.key === "Escape") {
      const modal = document.getElementById("code-modal");
      if (modal && !modal.hidden) {
        closeCodeModal();
      }
    }
  });

  // Reset & Render buttons
  document.getElementById("btn-reset").addEventListener("click", () => {
    applyPreset(state.activePreset, true);
  });
  document.getElementById("btn-render").addEventListener("click", () => {
    void triggerRender();
  });

  // Orientation segmented radio buttons
  for (const btn of document.querySelectorAll(".pg-seg-opt[data-orientation]")) {
    btn.addEventListener("click", () => {
      for (const other of document.querySelectorAll(".pg-seg-opt[data-orientation]")) {
        other.setAttribute("aria-checked", String(other === btn));
      }
      updateOptionsSummary();
      scheduleAutoRender();
    });
  }

  // Option inputs
  const optionIds = [
    "opt-format",
    "opt-width",
    "opt-height",
    "opt-scale",
    "opt-margin-top",
    "opt-margin-right",
    "opt-margin-bottom",
    "opt-margin-left",
    "opt-print-bg",
    "opt-header-footer",
    "opt-header-template",
    "opt-footer-template",
    "opt-tagged",
    "opt-pdfa",
  ];
  for (const id of optionIds) {
    const el = document.getElementById(id);
    if (!el) continue;
    const evt = el.tagName === "SELECT" || el.type === "checkbox" ? "change" : "input";
    el.addEventListener(evt, () => {
      updateOptionsSummary();
      scheduleAutoRender();
    });
  }

  // Download & Open in New Tab
  document.getElementById("btn-download").addEventListener("click", () => {
    if (!state.blobUrl) return;
    const a = document.createElement("a");
    a.href = state.blobUrl;
    a.download = updateDownloadFilename();
    document.body.appendChild(a);
    a.click();
    a.remove();
  });

  document.getElementById("btn-open-tab").addEventListener("click", () => {
    if (!state.blobUrl) return;
    window.open(state.blobUrl, "_blank", "noopener,noreferrer");
  });

  // Drop-In Code Modal
  document.getElementById("btn-code-modal").addEventListener("click", openCodeModal);
  document.getElementById("code-modal-close").addEventListener("click", closeCodeModal);
  document.getElementById("code-modal").addEventListener("click", (e) => {
    if (e.target === e.currentTarget) closeCodeModal();
  });
  for (const tabBtn of document.querySelectorAll("[data-code-tab]")) {
    tabBtn.addEventListener("click", () => {
      state.activeCodeTab = tabBtn.dataset.codeTab;
      refreshCodeModal();
    });
  }
  document.getElementById("code-modal-copy").addEventListener("click", async () => {
    const btn = document.getElementById("code-modal-copy");
    const text = document.getElementById("code-modal-pre").textContent || "";
    try {
      await navigator.clipboard.writeText(text);
      btn.textContent = "Copied!";
      btn.classList.add("copied");
      setTimeout(() => {
        btn.textContent = "Copy";
        btn.classList.remove("copied");
      }, 1600);
    } catch {
      btn.textContent = "Select & Copy";
      setTimeout(() => { btn.textContent = "Copy"; }, 1600);
    }
  });

  // Load initial preset (support optional ?preset= query param)
  const params = new URLSearchParams(window.location.search);
  const requestedPreset = params.get("preset");
  const initialPreset = requestedPreset && Object.hasOwn(PRESETS, requestedPreset)
    ? requestedPreset
    : "invoice";

  applyPreset(initialPreset, true);
}

if (document.readyState === "loading") {
  document.addEventListener("DOMContentLoaded", initPlayground, { once: true });
} else {
  initPlayground();
}
