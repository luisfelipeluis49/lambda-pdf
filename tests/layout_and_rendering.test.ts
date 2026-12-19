import { pdf } from "../mod.ts";

function assert(cond: unknown, msg?: string): asserts cond {
  if (!cond) throw new Error(msg ?? "Assertion failed");
}

// Valid 4x4 sky-blue PNG (base64 data URI) for testing embedded images without network access.
const TINY_PNG_DATA_URI =
  "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAQAAAAECAYAAACp8Z5+AAAAEklEQVR4nGOw2PvjPzJmIF0AACGeLsGnf+S4AAAAAElFTkSuQmCC";

async function extractPdfTextAndPages(
  bytes: Uint8Array,
): Promise<{ text: string; pages: number; info: string }> {
  const tmpPath = await Deno.makeTempFile({ suffix: ".pdf" });
  try {
    await Deno.writeFile(tmpPath, bytes);
    const infoRes = await new Deno.Command("pdfinfo", { args: [tmpPath] })
      .output();
    const info = new TextDecoder().decode(infoRes.stdout);
    const textRes = await new Deno.Command("pdftotext", {
      args: [tmpPath, "-"],
    }).output();
    const text = new TextDecoder().decode(textRes.stdout);
    const pagesMatch = info.match(/Pages:\s+(\d+)/);
    return {
      info,
      text,
      pages: pagesMatch ? Number(pagesMatch[1]) : 0,
    };
  } finally {
    await Deno.remove(tmpPath).catch(() => {});
  }
}

Deno.test("rich HTML/CSS invoice with Flexbox, Grid, gradients, shadows, images, links, lists, and entities", async () => {
  const html = `<!doctype html>
  <html lang="en">
    <head>
      <title>Invoice #INV-2026-042</title>
      <style>
        :root {
          --brand: #0f172a;
          --accent: #2563eb;
          --muted: #64748b;
          --surface: #f8fafc;
        }
        * { box-sizing: border-box; }
        body {
          margin: 0;
          font-family: sans-serif;
          color: #1e293b;
          font-size: 13px;
          line-height: 1.45;
        }
        .banner {
          background: linear-gradient(90deg, #0f172a, #1e3a8a);
          color: #ffffff;
          padding: 24px 28px;
          border-radius: 10px;
          display: flex;
          justify-content: space-between;
          align-items: center;
          box-shadow: 0 4px 12px rgba(15, 23, 42, 0.18);
        }
        .banner h1 { margin: 0; font-size: 24px; }
        .grid-cards {
          display: grid;
          grid-template-columns: repeat(3, 1fr);
          gap: 12px;
          margin: 18px 0;
        }
        .card {
          background: var(--surface);
          border: 1px solid #cbd5e1;
          border-radius: 8px;
          padding: 12px;
        }
        .card-wide { grid-column: span 2; }
        .label {
          font-size: 10px;
          text-transform: uppercase;
          letter-spacing: 0.8px;
          color: var(--muted);
          font-weight: 700;
        }
        table {
          width: 100%;
          border-collapse: collapse;
          margin-top: 14px;
        }
        th {
          background: #e2e8f0;
          text-align: left;
          padding: 8px 10px;
          border-bottom: 2px solid #94a3b8;
          font-size: 12px;
        }
        td {
          padding: 8px 10px;
          border-bottom: 1px solid #e2e8f0;
        }
        .num { text-align: right; font-family: monospace; }
        .notes {
          margin-top: 18px;
          padding: 12px 16px;
          border-left: 4px solid var(--accent);
          background: #eff6ff;
        }
        code {
          font-family: monospace;
          background: #e2e8f0;
          padding: 1px 4px;
          border-radius: 3px;
        }
      </style>
    </head>
    <body>
      <div class="banner">
        <div>
          <h1>ACME Cloud Corp &mdash; Invoice</h1>
          <div style="opacity: 0.85; font-size: 12px;">Invoice #INV-2026-042 &bull; Issued Dec 19, 2026</div>
        </div>
        <img src="${TINY_PNG_DATA_URI}" alt="ACME Logo" style="width: 44px; height: 44px; border-radius: 6px;" />
      </div>

      <div class="grid-cards">
        <div class="card card-wide">
          <div class="label">Bill To</div>
          <div><strong>Jane Doe</strong> &lt;jane@example.com&gt;</div>
          <div style="font-family: serif; font-style: italic;">42 Serverless Ave, Cloud City</div>
        </div>
        <div class="card">
          <div class="label">Amount Due</div>
          <div style="font-size: 20px; font-weight: 700; color: #1d4ed8;">&euro;1,450.00</div>
        </div>
      </div>

      <table>
        <thead>
          <tr>
            <th style="width: 55%;">Description</th>
            <th class="num" style="width: 15%;">Qty</th>
            <th class="num" style="width: 15%;">Unit</th>
            <th class="num" style="width: 15%;">Total</th>
          </tr>
        </thead>
        <tbody>
          <tr>
            <td>Serverless PDF Engine (<code>@pdfs/lambda-pdf</code>)</td>
            <td class="num">10</td>
            <td class="num">&euro;120.00</td>
            <td class="num">&euro;1,200.00</td>
          </tr>
          <tr>
            <td>Priority Support &amp; SLA</td>
            <td class="num">1</td>
            <td class="num">&euro;250.00</td>
            <td class="num">&euro;250.00</td>
          </tr>
          <tr>
            <td colspan="3" style="text-align: right; font-weight: bold;">Grand Total</td>
            <td class="num" style="font-weight: bold;">&euro;1,450.00</td>
          </tr>
        </tbody>
      </table>

      <div class="notes">
        <p style="margin: 0 0 6px 0;"><strong>Payment Terms:</strong> Net 30 days. Visit <a href="https://jsr.io/@pdfs/lambda-pdf">jsr.io/@pdfs/lambda-pdf</a> for docs.</p>
        <ul style="margin: 4px 0;">
          <li>Zero Chromium binary required</li>
          <li>Deterministic <em>Skia</em> vector output</li>
        </ul>
      </div>
    </body>
  </html>`;

  const bytes = await pdf(html, {
    format: "A4",
    printBackground: true,
    margin: { top: "14mm", right: "14mm", bottom: "14mm", left: "14mm" },
    outline: true,
  });

  const { text, pages } = await extractPdfTextAndPages(bytes);
  assert(pages === 1, `Expected 1-page invoice, got ${pages}`);
  assert(text.includes("ACME Cloud Corp"), "Missing heading");
  assert(text.includes("Jane Doe"), "Missing bill-to");
  assert(text.includes("Grand Total"), "Missing table footer row");
  assert(text.includes("Zero Chromium binary required"), "Missing list item");

  // Verify external hyperlink URI annotation is embedded in PDF!
  const rawAscii = new TextDecoder("latin1").decode(bytes);
  assert(
    rawAscii.includes("https://jsr.io/@pdfs/lambda-pdf"),
    "Expected clickable URI link annotation in PDF",
  );
});

Deno.test("multi-page table repeats <thead> cleanly across pages without slicing rows", async () => {
  const rows = Array.from(
    { length: 45 },
    (_, i) =>
      `<tr><td>ROW_ITEM_${
        String(i + 1).padStart(2, "0")
      }</td><td>Description for item ${
        i + 1
      }</td><td style="text-align:right;">$${(i + 1) * 10}.00</td></tr>`,
  ).join("\n");

  const html = `
    <style>
      body { font-family: sans-serif; font-size: 13px; margin: 0; }
      table { width: 100%; border-collapse: collapse; }
      th { background: #1e293b; color: #fff; padding: 8px; text-align: left; }
      td { padding: 8px; border-bottom: 1px solid #cbd5e1; }
    </style>
    <h1>Long Ledger Table</h1>
    <table>
      <thead>
        <tr><th>REPEATED_HEADER_CODE</th><th>Description</th><th style="text-align:right;">Amount</th></tr>
      </thead>
      <tbody>
        ${rows}
      </tbody>
    </table>
  `;

  const bytes = await pdf(html, {
    format: "A4",
    printBackground: true,
    margin: { top: "15mm", right: "15mm", bottom: "15mm", left: "15mm" },
  });

  const { text, pages } = await extractPdfTextAndPages(bytes);
  assert(pages >= 2, `Expected multi-page table (>=2 pages), got ${pages}`);
  assert(text.includes("ROW_ITEM_01"), "Missing first row");
  assert(text.includes("ROW_ITEM_45"), "Missing last row");

  // Count occurrences of REPEATED_HEADER_CODE — should appear on EVERY page of the table!
  const headerMatches = text.match(/REPEATED_HEADER_CODE/g) ?? [];
  assert(
    headerMatches.length >= 2,
    `Expected repeated <thead> across pages (>=2 occurrences), found ${headerMatches.length}`,
  );
});
