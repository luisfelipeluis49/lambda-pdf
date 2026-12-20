// Deployable Google Cloud Functions Gen2 (Cloud Run) benchmark harness for `@pdfs/lambda-pdf`.
// Mirrors the AWS Lambda & Cloudflare Workers benchmark fixtures (tier1, tier2, tier4, tier6).

import process from "node:process";
import functions from "@google-cloud/functions-framework";
import { pdf } from "@pdfs/lambda-pdf";

let invocations = 0;

const FIXTURES = {
  tier1: {
    html: `<!doctype html><html><head><style>
      body{font-family:sans-serif;margin:0;padding:12px;color:#111}
      .box{border:2px solid #111;border-radius:6px;padding:12px}
      .hdr{background:#111827;color:#fff;padding:10px 12px;display:flex;justify-content:space-between;align-items:center}
      .row{display:flex;justify-content:space-between;border-top:1px solid #d1d5db;padding:8px 0;font-size:12px}
    </style></head><body><div class="box">
      <div class="hdr"><strong>LAMBDA POST</strong><span>PRIORITY AIR</span></div>
      <div class="row"><div><strong>FROM</strong><br>Lambda Logistics Center #04</div><div><strong>HUB</strong><br>US-CENTRAL-1</div></div>
      <div class="row"><div><strong>SHIP TO</strong><br>Elena Rostova, 2140 Market St, San Francisco, CA</div><div><strong>WEIGHT</strong><br>2.40 KG</div></div>
      <svg width="320" height="48" viewBox="0 0 320 48"><rect x="10" y="4" width="4" height="40" fill="#111"/><rect x="18" y="4" width="2" height="40" fill="#111"/><rect x="26" y="4" width="6" height="40" fill="#111"/><rect x="38" y="4" width="3" height="40" fill="#111"/><rect x="46" y="4" width="8" height="40" fill="#111"/></svg>
    </div></body></html>`,
    options: { width: "100mm", height: "150mm", printBackground: true },
  },
  tier2: {
    html: `<!doctype html><html><head><style>
      body{font-family:sans-serif;color:#0f172a;margin:0;padding:24px;font-size:12px}
      .banner{background:linear-gradient(135deg,#0f172a,#1e3a8a);color:#fff;padding:20px;border-radius:8px;display:flex;justify-content:space-between}
      table{width:100%;border-collapse:collapse;margin-top:20px}
      th{background:#0f172a;color:#fff;text-align:left;padding:8px}
      td{border-bottom:1px solid #e2e8f0;padding:7px 8px}
      .num{text-align:right;font-family:monospace}
      .tot{font-size:16px;font-weight:700;text-align:right;margin-top:16px}
    </style></head><body>
      <div class="banner"><div><h1 style="margin:0;font-size:20px">CloudScale Systems Inc.</h1><div>Serverless Infrastructure &amp; Document Engineering</div></div><div style="text-align:right"><strong>INV-2026-0842</strong><br>Net 30</div></div>
      <table><thead><tr><th>SKU</th><th>Description</th><th class="num">Qty</th><th class="num">Unit</th><th class="num">Total</th></tr></thead><tbody>
      ${
      Array.from({ length: 14 }, (_, i) =>
        `<tr><td>LP-${
          String(i + 1).padStart(2, "0")
        }</td><td>Serverless PDF Workload Tier ${i + 1}</td><td class="num">${
          (i % 4) + 1
        }</td><td class="num">$${
          (140 + i * 25).toFixed(2)
        }</td><td class="num">$${
          (((i % 4) + 1) * (140 + i * 25)).toFixed(2)
        }</td></tr>`).join("")
    }
      </tbody></table>
      <div class="tot">Grand Total (USD): $7,193.21</div>
    </body></html>`,
    options: {
      format: "A4",
      printBackground: true,
      margin: { top: "12mm", right: "12mm", bottom: "12mm", left: "12mm" },
    },
  },
  tier4: {
    html: `<!doctype html><html><head><style>
      body{font-family:sans-serif;font-size:10px;color:#111}
      table{width:100%;border-collapse:collapse}
      th{background:#1e293b;color:#fff;padding:5px;text-align:left}
      td{border-bottom:1px solid #e2e8f0;padding:4px 5px}
      tr:nth-child(even) td{background:#f8fafc}
    </style></head><body>
      <h2>Q4 Financial Ledger — 240 Entries</h2>
      <table><thead><tr><th>Date</th><th>Account</th><th>Reference</th><th>Debit</th><th>Credit</th><th>Balance</th></tr></thead><tbody>
      ${
      Array.from({ length: 240 }, (_, i) =>
        `<tr><td>2026-12-${String((i % 28) + 1).padStart(2, "0")}</td><td>ACC-${
          1000 + (i % 12)
        }</td><td>TXN-${100000 + i}</td><td>$${
          (i * 12.5).toFixed(2)
        }</td><td>$${(i * 8.25).toFixed(2)}</td><td>$${
          (50000 + i * 4.25).toFixed(2)
        }</td></tr>`).join("")
    }
      </tbody></table>
    </body></html>`,
    options: {
      format: "A4",
      landscape: true,
      printBackground: true,
      margin: { top: "10mm", right: "10mm", bottom: "10mm", left: "10mm" },
    },
  },
};

functions.http("lambdaPdfBench", async (req, res) => {
  const path = req.path || "/";
  if (path === "/health") {
    res.json({
      ok: true,
      runtime: "gcp-cloud-functions-gen2",
      cold: invocations === 0,
      invocations,
      node: process.version,
      memRssMb: Math.round((process.memoryUsage().rss / 1048576) * 10) / 10,
    });
    return;
  }
  const tier = String(req.query.tier || "tier2");
  const fixture = FIXTURES[tier] || FIXTURES.tier2;
  const cold = invocations === 0;
  invocations++;
  const t0 = performance.now();
  const bytes = await pdf(fixture.html, fixture.options);
  const renderMs = Math.round((performance.now() - t0) * 100) / 100;
  const mem = process.memoryUsage();
  res.json({
    ok: true,
    runtime: "gcp-cloud-functions-gen2",
    cold,
    tier,
    renderMs,
    pdfBytes: bytes.byteLength,
    invocations,
    rssMb: Math.round((mem.rss / 1048576) * 10) / 10,
    heapUsedMb: Math.round((mem.heapUsed / 1048576) * 10) / 10,
  });
});
