/**
 * Deployable Cloudflare Workers edge benchmark harness for `@pdfs/lambda-pdf`.
 *
 * Swap `"@pdfs/lambda-pdf/wasm.wasm"` (~2.82 MiB gzip upload) for
 * `"@pdfs/lambda-pdf/wasm-lite.wasm"` (~2.48 MiB gzip upload, ~536 KB headroom
 * under Cloudflare's 3.000 MiB Free Plan cap) for smaller edge uploads.
 */

import wasm from "@pdfs/lambda-pdf/wasm-lite.wasm";
import { init, pdf, type PDFOptions } from "@pdfs/lambda-pdf/workers";

init(wasm);

interface CloudflareRequest extends Request {
  readonly cf?: {
    readonly colo?: string;
  };
}

interface BenchmarkFixture {
  readonly html: string;
  readonly options: PDFOptions;
}

type BenchmarkTier = "tier1" | "tier2" | "tier4" | "tier6";

let invocations = 0;

function round2(n: number): number {
  return Number.isFinite(n) ? Math.round(n * 100) / 100 : 0;
}

function buildTier1Fixture(): BenchmarkFixture {
  const html = `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8" />
<title>Shipping Label LP-9400-1118-9922</title>
<style>
  * { box-sizing: border-box; }
  body { margin: 0; font-family: sans-serif; color: #0f172a; font-size: 11px; }
  .frame { border: 2px solid #0f172a; border-radius: 6px; overflow: hidden; }
  .band { display: flex; justify-content: space-between; align-items: center; background: #0f172a; color: #fff; padding: 10px 12px; }
  .mark { font-size: 18px; font-weight: 700; letter-spacing: 1px; }
  .badge { background: #fff; color: #0f172a; font-weight: 700; padding: 3px 8px; border-radius: 4px; }
  .strip { display: flex; justify-content: space-between; padding: 8px 12px; background: #f1f5f9; border-bottom: 2px solid #0f172a; font-weight: 700; }
  .addr { display: flex; gap: 12px; padding: 10px 12px; border-bottom: 1px solid #cbd5e1; }
  .col { flex: 1; }
  .label { font-size: 9px; text-transform: uppercase; color: #64748b; font-weight: 700; margin-bottom: 3px; }
  .barcode { padding: 12px; text-align: center; }
  .tracking { font-family: monospace; font-size: 12px; font-weight: 700; margin-top: 6px; letter-spacing: 1px; }
</style>
</head>
<body>
  <div class="frame">
    <div class="band"><span class="mark">LAMBDA EXPRESS</span><span class="badge">PRIORITY 2-DAY</span></div>
    <div class="strip"><span>ZONE 4B / HUB SEA-09</span><span>WT 2.4 LB</span></div>
    <div class="addr">
      <div class="col"><div class="label">From</div><strong>Fulfillment Center West</strong><br />410 Terry Ave N<br />Seattle, WA 98109</div>
      <div class="col"><div class="label">Ship To</div><strong>Ada Lovelace</strong><br />1200 Innovation Way<br />Austin, TX 78701</div>
    </div>
    <div class="barcode">
      <svg width="260" height="48" viewBox="0 0 260 48" xmlns="http://www.w3.org/2000/svg">
        <rect x="0" y="0" width="260" height="48" fill="#ffffff"/>
        <rect x="8" y="4" width="4" height="40" fill="#0f172a"/>
        <rect x="16" y="4" width="2" height="40" fill="#0f172a"/>
        <rect x="22" y="4" width="6" height="40" fill="#0f172a"/>
        <rect x="32" y="4" width="2" height="40" fill="#0f172a"/>
        <rect x="38" y="4" width="4" height="40" fill="#0f172a"/>
        <rect x="48" y="4" width="6" height="40" fill="#0f172a"/>
        <rect x="58" y="4" width="2" height="40" fill="#0f172a"/>
        <rect x="64" y="4" width="4" height="40" fill="#0f172a"/>
        <rect x="74" y="4" width="2" height="40" fill="#0f172a"/>
        <rect x="80" y="4" width="6" height="40" fill="#0f172a"/>
        <rect x="92" y="4" width="4" height="40" fill="#0f172a"/>
        <rect x="102" y="4" width="2" height="40" fill="#0f172a"/>
        <rect x="108" y="4" width="6" height="40" fill="#0f172a"/>
        <rect x="120" y="4" width="4" height="40" fill="#0f172a"/>
        <rect x="128" y="4" width="2" height="40" fill="#0f172a"/>
        <rect x="136" y="4" width="6" height="40" fill="#0f172a"/>
        <rect x="148" y="4" width="4" height="40" fill="#0f172a"/>
        <rect x="158" y="4" width="2" height="40" fill="#0f172a"/>
        <rect x="166" y="4" width="6" height="40" fill="#0f172a"/>
        <rect x="178" y="4" width="4" height="40" fill="#0f172a"/>
        <rect x="188" y="4" width="2" height="40" fill="#0f172a"/>
        <rect x="196" y="4" width="6" height="40" fill="#0f172a"/>
        <rect x="208" y="4" width="4" height="40" fill="#0f172a"/>
        <rect x="218" y="4" width="2" height="40" fill="#0f172a"/>
        <rect x="226" y="4" width="6" height="40" fill="#0f172a"/>
        <rect x="238" y="4" width="4" height="40" fill="#0f172a"/>
        <rect x="246" y="4" width="4" height="40" fill="#0f172a"/>
      </svg>
      <div class="tracking">LP-9400-1118-9922-3847-10</div>
    </div>
  </div>
</body>
</html>`;
  return {
    html,
    options: {
      width: "4in",
      height: "6in",
      printBackground: true,
      margin: { top: "0.2in", right: "0.2in", bottom: "0.2in", left: "0.2in" },
    },
  };
}

function buildTier2Fixture(): BenchmarkFixture {
  const items: ReadonlyArray<readonly [string, string, number, number]> = [
    ["LP-CORE-01", "Lambda-PDF Serverless Engine License (Annual)", 1, 1200],
    ["LP-WASM-02", "Multi-Region Edge Worker Deployment Pack", 4, 180],
    ["LP-FONT-03", "Enterprise Embedded Typography Bundle", 2, 145],
    ["LP-PDFUA-4", "Tagged PDF / Accessibility Compliance Module", 1, 350],
    ["LP-GRID-05", "High-Density Financial Ledger Template Kit", 2, 110],
    ["LP-CHRT-06", "Procedural Vector & Raster Charting Add-on", 1, 240],
    ["LP-SIGN-07", "Deterministic Checksum Verification Pipeline", 1, 195],
    ["LP-MIGR-08", "Puppeteer-to-Lambda-PDF Migration Advisory", 6, 165],
  ];
  let subtotal = 0;
  const rows = items.map(([sku, desc, qty, unit]) => {
    const line = qty * unit;
    subtotal += line;
    return `<tr><td><code>${sku}</code></td><td>${desc}</td><td class="num">${qty}</td><td class="num">$${
      unit.toFixed(2)
    }</td><td class="num">$${line.toFixed(2)}</td></tr>`;
  }).join("");
  const tax = subtotal * 0.0825;
  const total = subtotal + tax;

  const html = `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8" />
<title>Invoice INV-2026-1042</title>
<style>
  * { box-sizing: border-box; }
  body { font-family: sans-serif; color: #0f172a; margin: 0; font-size: 12px; line-height: 1.45; }
  .header { display: flex; justify-content: space-between; align-items: flex-start; border-bottom: 2px solid #0f172a; padding-bottom: 16px; margin-bottom: 20px; }
  .brand { display: flex; align-items: center; gap: 12px; }
  .brand h1 { margin: 0; font-size: 20px; }
  .meta { text-align: right; font-size: 11px; color: #475569; }
  .meta strong { color: #0f172a; font-size: 15px; display: block; margin-bottom: 4px; }
  .parties { display: flex; justify-content: space-between; gap: 24px; margin-bottom: 20px; }
  .card { flex: 1; background: #f8fafc; border: 1px solid #e2e8f0; border-radius: 6px; padding: 12px; }
  .card h3 { margin: 0 0 6px; font-size: 10px; text-transform: uppercase; color: #64748b; }
  table { width: 100%; border-collapse: collapse; margin-bottom: 18px; }
  th { background: #0f172a; color: #fff; text-align: left; padding: 8px 10px; font-size: 11px; }
  td { padding: 8px 10px; border-bottom: 1px solid #e2e8f0; }
  .num { text-align: right; font-family: monospace; }
  .totals { width: 260px; margin-left: auto; border: 1px solid #cbd5e1; border-radius: 6px; padding: 12px; background: #f8fafc; }
  .totals-row { display: flex; justify-content: space-between; margin-bottom: 6px; }
  .totals-row.grand { border-top: 2px solid #0f172a; padding-top: 8px; margin-top: 8px; font-weight: 700; font-size: 14px; }
</style>
</head>
<body>
  <div class="header">
    <div class="brand">
      <svg width="36" height="36" viewBox="0 0 36 36" xmlns="http://www.w3.org/2000/svg">
        <rect width="36" height="36" rx="8" fill="#0f172a"/>
        <path d="M10 26V10h6v11h10v5H10z" fill="#38bdf8"/>
      </svg>
      <div><h1>Lambda PDF Labs</h1><div style="color:#64748b;font-size:11px;">Serverless Document Infrastructure</div></div>
    </div>
    <div class="meta"><strong>INVOICE #INV-2026-1042</strong>Issued: 2026-12-19<br />Due: 2027-01-18 (Net 30)</div>
  </div>
  <div class="parties">
    <div class="card"><h3>Bill To</h3><strong>Northstar Cloud Systems Inc.</strong><br />800 Congress Ave, Suite 1400<br />Austin, TX 78701</div>
    <div class="card"><h3>Payment Details</h3>ACH Routing: 121000358<br />Account: ****4829<br />Currency: USD</div>
  </div>
  <table>
    <thead><tr><th>SKU</th><th>Description</th><th class="num">Qty</th><th class="num">Unit</th><th class="num">Amount</th></tr></thead>
    <tbody>${rows}</tbody>
  </table>
  <div class="totals">
    <div class="totals-row"><span>Subtotal</span><span>$${
    subtotal.toFixed(2)
  }</span></div>
    <div class="totals-row"><span>Tax (8.25%)</span><span>$${
    tax.toFixed(2)
  }</span></div>
    <div class="totals-row grand"><span>Total Due</span><span>$${
    total.toFixed(2)
  }</span></div>
  </div>
</body>
</html>`;
  return {
    html,
    options: {
      format: "A4",
      printBackground: true,
      margin: { top: "18mm", right: "15mm", bottom: "18mm", left: "15mm" },
    },
  };
}

function buildTier4Fixture(): BenchmarkFixture {
  const categories = [
    "Cloud Compute",
    "Edge Bandwidth",
    "Storage IOPS",
    "Database Replicas",
    "Observability",
    "Enterprise Support",
  ];
  const rows: string[] = [];
  let runningBalance = 250000;
  for (let i = 1; i <= 180; i++) {
    const amount = ((i * 73) % 490) + 25.5;
    const isCredit = i % 7 === 0;
    runningBalance += isCredit ? amount : -amount;
    const month = String(((i - 1) % 12) + 1).padStart(2, "0");
    const day = String(((i * 3) % 28) + 1).padStart(2, "0");
    rows.push(
      `<tr><td><code>TX-${
        String(i).padStart(4, "0")
      }</code></td><td>2026-${month}-${day}</td><td>${
        categories[i % categories.length]
      }</td><td>Cost Center #${(i % 9) + 1}</td><td class="num">${
        isCredit ? `+$${amount.toFixed(2)}` : `-$${amount.toFixed(2)}`
      }</td><td class="num">$${runningBalance.toFixed(2)}</td></tr>`,
    );
  }
  const html = `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8" />
<title>FY2026 Financial Ledger</title>
<style>
  * { box-sizing: border-box; }
  body { font-family: sans-serif; color: #0f172a; margin: 0; font-size: 10px; }
  h1 { margin: 0 0 6px; font-size: 18px; }
  .kpis { display: flex; gap: 10px; margin: 12px 0 16px; }
  .kpi { flex: 1; background: #f1f5f9; border: 1px solid #cbd5e1; border-radius: 6px; padding: 8px 10px; }
  .kpi .lbl { font-size: 9px; text-transform: uppercase; color: #64748b; }
  .kpi .val { font-size: 15px; font-weight: 700; margin-top: 2px; }
  table { width: 100%; border-collapse: collapse; }
  thead { display: table-header-group; }
  tr { break-inside: avoid; }
  th { background: #0f172a; color: #fff; text-align: left; padding: 6px 8px; font-size: 9px; }
  td { padding: 5px 8px; border-bottom: 1px solid #e2e8f0; }
  tbody tr:nth-child(even) { background: #f8fafc; }
  .num { text-align: right; font-family: monospace; }
</style>
</head>
<body>
  <h1>FY2026 General Ledger Audit Trail (180 Entries)</h1>
  <div class="kpis">
    <div class="kpi"><div class="lbl">Opening Balance</div><div class="val">$250,000.00</div></div>
    <div class="kpi"><div class="lbl">Closing Balance</div><div class="val">$${
    runningBalance.toFixed(2)
  }</div></div>
    <div class="kpi"><div class="lbl">Entries</div><div class="val">180</div></div>
  </div>
  <table>
    <thead><tr><th>Ref</th><th>Date</th><th>Category</th><th>Department</th><th class="num">Delta</th><th class="num">Balance</th></tr></thead>
    <tbody>${rows.join("")}</tbody>
  </table>
</body>
</html>`;
  return {
    html,
    options: {
      format: "A4",
      printBackground: true,
      margin: { top: "14mm", right: "12mm", bottom: "14mm", left: "12mm" },
    },
  };
}

function buildTier6Fixture(): BenchmarkFixture {
  const sections: string[] = [];
  for (let s = 1; s <= 48; s++) {
    const miniRows: string[] = [];
    for (let r = 1; r <= 6; r++) {
      miniRows.push(
        `<tr><td>Metric ${s}.${r}</td><td>Edge Shard ${
          (s + r) % 8
        }</td><td class="num">${
          (12.4 + ((s * r) % 45)).toFixed(2)
        } ms</td><td class="num">${
          (99.9 + ((r % 9) * 0.01)).toFixed(2)
        }%</td></tr>`,
      );
    }
    sections.push(`
      <section class="chapter">
        <h2>Section ${s}: Edge PDF Telemetry &amp; Layout Stress Block</h2>
        <p>Automated pagination stress paragraph for chapter ${s}. Validates Skia vector text shaping, CSS Flexbox cards, repeating table styling, and deterministic memory bounds inside Cloudflare Workers isolates.</p>
        <div class="callout"><strong>Checkpoint #${s}:</strong> Peak Wasm heap stability verified across consecutive pages with zero nodejs_compat.</div>
        <table>
          <thead><tr><th>Metric</th><th>Shard</th><th class="num">p95 Latency</th><th class="num">Availability</th></tr></thead>
          <tbody>${miniRows.join("")}</tbody>
        </table>
      </section>`);
  }
  const html = `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8" />
<title>Tier 6 Stress Megadoc (48 Chapters)</title>
<style>
  * { box-sizing: border-box; }
  body { font-family: sans-serif; color: #0f172a; margin: 0; font-size: 11px; line-height: 1.45; }
  .chapter { page-break-after: always; }
  .chapter:last-child { page-break-after: auto; }
  h2 { margin: 0 0 8px; padding-bottom: 6px; border-bottom: 2px solid #0284c7; font-size: 16px; }
  .callout { background: #f0f9ff; border-left: 4px solid #0284c7; padding: 8px 12px; margin: 10px 0 12px; }
  table { width: 100%; border-collapse: collapse; margin-top: 8px; }
  th { background: #1e293b; color: #fff; text-align: left; padding: 6px 8px; }
  td { padding: 6px 8px; border-bottom: 1px solid #cbd5e1; }
  .num { text-align: right; font-family: monospace; }
</style>
</head>
<body>${sections.join("")}</body>
</html>`;
  return {
    html,
    options: {
      format: "A4",
      printBackground: true,
      margin: { top: "14mm", right: "14mm", bottom: "14mm", left: "14mm" },
    },
  };
}

const FIXTURES: Record<BenchmarkTier, () => BenchmarkFixture> = {
  tier1: buildTier1Fixture,
  tier2: buildTier2Fixture,
  tier4: buildTier4Fixture,
  tier6: buildTier6Fixture,
};

function isBenchmarkTier(value: string): value is BenchmarkTier {
  return value === "tier1" || value === "tier2" || value === "tier4" ||
    value === "tier6";
}

function jsonResponse(data: unknown, status = 200): Response {
  return new Response(JSON.stringify(data), {
    status,
    headers: {
      "content-type": "application/json; charset=utf-8",
      "cache-control": "no-store",
    },
  });
}

export default {
  async fetch(request: CloudflareRequest): Promise<Response> {
    const url = new URL(request.url);
    const colo = request.cf?.colo ?? "local";

    try {
      if (url.pathname === "/health" && request.method === "GET") {
        return jsonResponse({
          ok: true,
          runtime: "cloudflare-workers",
          cold: invocations === 0,
          invocations,
          colo,
        });
      }

      if (url.pathname === "/bench" && request.method === "GET") {
        const tierParam = url.searchParams.get("tier") ?? "tier2";
        if (!isBenchmarkTier(tierParam)) {
          return jsonResponse(
            {
              ok: false,
              error:
                `Invalid tier "${tierParam}". Use tier1, tier2, tier4, or tier6.`,
            },
            400,
          );
        }

        const cold = invocations === 0;
        invocations += 1;

        const fixture = FIXTURES[tierParam]();
        const t0 = performance.now();
        const bytes = await pdf(fixture.html, fixture.options);
        const renderMs = round2(performance.now() - t0);

        const magic = new TextDecoder().decode(bytes.subarray(0, 5));
        if (magic !== "%PDF-") {
          return jsonResponse(
            { ok: false, error: `Invalid PDF magic header: ${magic}` },
            500,
          );
        }

        return jsonResponse({
          ok: true,
          cold,
          tier: tierParam,
          renderMs,
          pdfBytes: bytes.byteLength,
          invocations,
          colo,
        });
      }

      if (url.pathname === "/render" && request.method === "POST") {
        const body = (await request.json()) as {
          html?: string;
          options?: PDFOptions;
        };
        if (typeof body.html !== "string" || body.html.length === 0) {
          return jsonResponse(
            { ok: false, error: "Request body must include non-empty `html`." },
            400,
          );
        }

        const cold = invocations === 0;
        invocations += 1;

        const t0 = performance.now();
        const bytes = await pdf(body.html, body.options);
        const renderMs = round2(performance.now() - t0);

        return new Response(new Uint8Array(bytes), {
          status: 200,
          headers: {
            "content-type": "application/pdf",
            "cache-control": "no-store",
            "x-render-ms": renderMs.toFixed(2),
            "x-cf-colo": colo,
            "x-cold": String(cold),
          },
        });
      }

      return jsonResponse(
        {
          ok: false,
          error:
            "Not found. Use GET /health, GET /bench?tier=tier2, or POST /render.",
        },
        404,
      );
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      return jsonResponse({ ok: false, error: msg, colo }, 500);
    }
  },
};
