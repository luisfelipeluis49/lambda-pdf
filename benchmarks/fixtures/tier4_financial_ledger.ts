import type { ComplexityFixture } from "../schema.ts";

const ACCOUNTS = [
  "4010 SaaS Subscriptions",
  "4020 Enterprise Licensing",
  "5110 Cloud Compute (AWS)",
  "5120 Edge Bandwidth & CDN",
  "6100 Engineering Payroll",
  "6240 Security & Audits",
] as const;

const COST_CENTERS = ["US-EAST", "US-WEST", "EU-CENTRAL", "AP-NORTH"] as const;

function fmtAmount(val: number): string {
  const sign = val < 0 ? "-" : "";
  const abs = Math.abs(val).toFixed(2).replace(/\B(?=(\d{3})+(?!\d))/g, ",");
  return `${sign}$${abs}`;
}

function buildLedgerRows(): {
  rowsHtml: string;
  totalDebit: number;
  totalCredit: number;
  endingBalance: number;
} {
  const parts: string[] = [];
  let runningBalance = 250_000.0;
  let totalDebit = 0;
  let totalCredit = 0;

  let qDebit = 0;
  let qCredit = 0;

  for (let i = 1; i <= 180; i++) {
    const quarter = Math.ceil(i / 45);
    const monthNum = Math.min(12, Math.floor(((i - 1) * 12) / 180) + 1);
    const dayNum = ((i * 7) % 27) + 1;
    const dateStr = `2026-${String(monthNum).padStart(2, "0")}-${
      String(dayNum).padStart(2, "0")
    }`;
    const txnId = `TXN-2026-${String(i).padStart(4, "0")}`;
    const account = ACCOUNTS[(i - 1) % ACCOUNTS.length];
    const center = COST_CENTERS[(i * 3) % COST_CENTERS.length];

    const isCredit = i % 3 === 0;
    const baseAmt = 450 + ((i * 173) % 4250) + ((i * 37) % 99) / 100;
    const debit = isCredit ? 0 : Math.round(baseAmt * 100) / 100;
    const credit = isCredit ? Math.round((baseAmt * 1.65) * 100) / 100 : 0;

    runningBalance = Math.round((runningBalance + credit - debit) * 100) / 100;
    totalDebit = Math.round((totalDebit + debit) * 100) / 100;
    totalCredit = Math.round((totalCredit + credit) * 100) / 100;
    qDebit = Math.round((qDebit + debit) * 100) / 100;
    qCredit = Math.round((qCredit + credit) * 100) / 100;

    const zebra = i % 2 === 0 ? ' class="alt"' : "";
    parts.push(`<tr${zebra}>
      <td class="mono">${txnId}</td>
      <td class="mono">${dateStr}</td>
      <td>${account}</td>
      <td class="mono">${center}</td>
      <td class="num">${debit > 0 ? fmtAmount(debit) : "&mdash;"}</td>
      <td class="num">${credit > 0 ? fmtAmount(credit) : "&mdash;"}</td>
      <td class="num">${fmtAmount(runningBalance)}</td>
    </tr>`);

    if (i % 45 === 0) {
      parts.push(`<tr class="subtotal-row">
        <td colspan="4" class="subtotal-label">Q${quarter} 2026 Quarterly Subtotal (45 Transactions)</td>
        <td class="num">${fmtAmount(qDebit)}</td>
        <td class="num">${fmtAmount(qCredit)}</td>
        <td class="num">${fmtAmount(runningBalance)}</td>
      </tr>`);
      qDebit = 0;
      qCredit = 0;
    }
  }

  parts.push(`<tr class="grand-total-row">
    <td colspan="4" class="subtotal-label">FY 2026 Annual Ledger Total (180 Transactions)</td>
    <td class="num">${fmtAmount(totalDebit)}</td>
    <td class="num">${fmtAmount(totalCredit)}</td>
    <td class="num">${fmtAmount(runningBalance)}</td>
  </tr>`);

  return {
    rowsHtml: parts.join("\n"),
    totalDebit,
    totalCredit,
    endingBalance: runningBalance,
  };
}

const ledger = buildLedgerRows();

const html = `<!doctype html>
<html lang="en">
  <head>
    <meta charset="utf-8" />
    <title>FY 2026 General Financial Ledger — Northwind Holdings</title>
    <style>
      * { box-sizing: border-box; }
      body {
        margin: 0;
        padding: 0;
        font-family: sans-serif;
        color: #0f172a;
        font-size: 10px;
        line-height: 1.35;
      }
      .ledger-header {
        background: linear-gradient(90deg, #0f172a, #1e293b);
        color: #ffffff;
        padding: 14px 18px;
        border-radius: 6px;
        display: flex;
        justify-content: space-between;
        align-items: center;
        margin-bottom: 12px;
      }
      .ledger-header h1 {
        margin: 0;
        font-size: 14.5px;
      }
      .ledger-sub {
        font-size: 10px;
        color: #cbd5e1;
        margin-top: 2px;
      }
      .kpi-strip {
        display: flex;
        gap: 14px;
      }
      .kpi-box {
        background: #1e293b;
        border: 1px solid #334155;
        border-radius: 5px;
        padding: 6px 10px;
        text-align: right;
      }
      .kpi-label {
        font-size: 8.5px;
        text-transform: uppercase;
        color: #94a3b8;
        letter-spacing: 0.6px;
      }
      .kpi-val {
        font-family: monospace;
        font-size: 12px;
        font-weight: 700;
        color: #38bdf8;
      }
      table {
        width: 100%;
        border-collapse: collapse;
        font-size: 9.5px;
      }
      th {
        background: #1e3a8a;
        color: #ffffff;
        text-align: left;
        padding: 7px 8px;
        font-size: 9px;
        text-transform: uppercase;
        border-bottom: 2px solid #0f172a;
      }
      td {
        padding: 5.5px 8px;
        border-bottom: 1px solid #e2e8f0;
      }
      tr.alt td {
        background: #f8fafc;
      }
      .mono {
        font-family: monospace;
        font-size: 9px;
      }
      .num {
        text-align: right;
        font-family: monospace;
        font-size: 9px;
      }
      .subtotal-row td {
        background: #e0f2fe;
        border-top: 1.5px solid #0284c7;
        border-bottom: 1.5px solid #0284c7;
        font-weight: 700;
        color: #0c4a6e;
      }
      .grand-total-row td {
        background: #dbeafe;
        border-top: 2px solid #1d4ed8;
        border-bottom: 2px solid #1d4ed8;
        font-weight: 700;
        font-size: 10px;
        color: #0f172a;
      }
      .subtotal-label {
        text-align: right;
        font-weight: 700;
      }
    </style>
  </head>
  <body>
    <div class="ledger-header">
      <div>
        <h1>FY 2026 Consolidated General Financial Ledger</h1>
        <div class="ledger-sub">Northwind Holdings LLC &bull; Audited Trial Register &bull; 180 Posted Entries</div>
      </div>
      <div class="kpi-strip">
        <div class="kpi-box">
          <div class="kpi-label">Total Debits</div>
          <div class="kpi-val">${fmtAmount(ledger.totalDebit)}</div>
        </div>
        <div class="kpi-box">
          <div class="kpi-label">Total Credits</div>
          <div class="kpi-val">${fmtAmount(ledger.totalCredit)}</div>
        </div>
        <div class="kpi-box">
          <div class="kpi-label">Ending Balance</div>
          <div class="kpi-val">${fmtAmount(ledger.endingBalance)}</div>
        </div>
      </div>
    </div>

    <table>
      <thead>
        <tr>
          <th style="width: 14%;">LEDGER_COL_TXN</th>
          <th style="width: 11%;">Post Date</th>
          <th style="width: 27%;">GL Account</th>
          <th style="width: 10%;">Region</th>
          <th class="num" style="width: 12%;">Debit</th>
          <th class="num" style="width: 12%;">Credit</th>
          <th class="num" style="width: 14%;">Running Balance</th>
        </tr>
      </thead>
      <tbody>
        ${ledger.rowsHtml}
      </tbody>
    </table>
  </body>
</html>`;

export const TIER4_FINANCIAL_LEDGER: ComplexityFixture = {
  id: "tier4-financial-ledger",
  tier: 4,
  name: "Landscape Financial Ledger Report",
  category: "Tabular / Multi-Page Pagination",
  description:
    "A4 landscape multi-page financial ledger with 180 transaction rows, repeating thead across every page, quarterly colspan subtotals, zebra striping, monospace numeric alignment, and running header/footer.",
  html,
  pdfOptions: {
    format: "A4",
    landscape: true,
    printBackground: true,
    margin: { top: "18mm", right: "12mm", bottom: "18mm", left: "12mm" },
    displayHeaderFooter: true,
    headerTemplate:
      `<div style="font-size:8.5px; color:#64748b; width:100%; padding:0 12mm; display:flex; justify-content:space-between;">
        <span class="title"></span>
        <span>Period: FY 2026 (Jan 01 &ndash; Dec 31)</span>
      </div>`,
    footerTemplate:
      `<div style="font-size:8.5px; color:#64748b; width:100%; padding:0 12mm; display:flex; justify-content:space-between;">
        <span>CONFIDENTIAL &mdash; INTERNAL AUDIT LEDGER</span>
        <span>Page <span class="pageNumber"></span> of <span class="totalPages"></span></span>
      </div>`,
    tagged: true,
  },
  expectedMinPages: 5,
  expectedMaxPages: 16,
};
