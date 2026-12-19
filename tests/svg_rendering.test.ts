import { pdf } from "../mod.ts";

function assert(cond: unknown, msg?: string): asserts cond {
  if (!cond) throw new Error(msg ?? "Assertion failed");
}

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

Deno.test("renders inline vector <svg> bar chart, logo, gradients, and extracts SVG <text>", async () => {
  const html = `<!doctype html>
  <html lang="en">
    <head>
      <title>Quarterly Vector Report</title>
      <style>
        body {
          margin: 24px;
          font-family: sans-serif;
          color: #0f172a;
        }
        .header {
          display: flex;
          align-items: center;
          gap: 14px;
          margin-bottom: 20px;
          color: #2563eb;
        }
        .brand-logo {
          width: 48px;
          height: 48px;
        }
        .chart-card {
          border: 1px solid #cbd5e1;
          border-radius: 8px;
          padding: 16px;
          background: #ffffff;
        }
        .bar-chart {
          width: 100%;
          max-width: 520px;
        }
      </style>
    </head>
    <body>
      <div class="header">
        <svg class="brand-logo" viewBox="0 0 48 48" xmlns="http://www.w3.org/2000/svg" aria-label="Acme Vector Mark">
          <defs>
            <radialGradient id="badgeGlow" cx="50%" cy="50%" r="50%" fx="35%" fy="35%">
              <stop offset="0%" stop-color="#60a5fa" />
              <stop offset="100%" stop-color="#1d4ed8" />
            </radialGradient>
          </defs>
          <circle cx="24" cy="24" r="22" fill="url(#badgeGlow)" />
          <path d="M14 25l7 7 13-15" fill="none" stroke="#ffffff" stroke-width="4" stroke-linecap="round" stroke-linejoin="round" />
        </svg>
        <div>
          <h1 style="margin: 0; font-size: 20px;">Quarterly Revenue Dashboard</h1>
          <div style="font-size: 12px; color: #64748b;">Native Skia Vector SVG Output</div>
        </div>
      </div>

      <div class="chart-card">
        <svg class="bar-chart" viewBox="0 0 480 220" xmlns="http://www.w3.org/2000/svg">
          <defs>
            <linearGradient id="barGrad" x1="0%" y1="0%" x2="0%" y2="100%">
              <stop offset="0%" stop-color="#3b82f6" />
              <stop offset="100%" stop-color="#1e40af" />
            </linearGradient>
          </defs>
          <rect x="0" y="0" width="480" height="220" rx="8" fill="#f8fafc" />
          <g stroke="#e2e8f0" stroke-width="1" stroke-dasharray="4 3">
            <line x1="48" y1="40" x2="450" y2="40" />
            <line x1="48" y1="100" x2="450" y2="100" />
            <line x1="48" y1="160" x2="450" y2="160" />
          </g>
          <g transform="translate(64, 0)">
            <rect x="0" y="90" width="56" height="90" rx="4" fill="url(#barGrad)" />
            <rect x="96" y="60" width="56" height="120" rx="4" fill="url(#barGrad)" />
            <rect x="192" y="45" width="56" height="135" rx="4" fill="url(#barGrad)" />
            <rect x="288" y="25" width="56" height="155" rx="4" fill="url(#barGrad)" />
          </g>
          <polyline points="92,85 188,55 284,40 380,20" fill="none" stroke="#f59e0b" stroke-width="2.5" />
          <text x="92" y="200" text-anchor="middle" font-size="12" fill="#334155">Q1-2026</text>
          <text x="188" y="200" text-anchor="middle" font-size="12" fill="#334155">Q2-2026</text>
          <text x="284" y="200" text-anchor="middle" font-size="12" fill="#334155">Q3-2026</text>
          <text x="380" y="200" text-anchor="middle" font-size="12" fill="#334155">Q4-2026</text>
          <text x="240" y="18" text-anchor="middle" font-size="13" font-weight="bold" fill="#0f172a">
            Annual Growth <tspan fill="#16a34a">+42%</tspan>
          </text>
        </svg>
      </div>
    </body>
  </html>`;

  const bytes = await pdf(html, { format: "A4", printBackground: true });
  assert(bytes.length > 2000, "Expected non-trivial PDF output");
  const header = new TextDecoder().decode(bytes.subarray(0, 5));
  assert(header === "%PDF-", `Expected %PDF- header, got ${header}`);

  const { text, pages } = await extractPdfTextAndPages(bytes);
  assert(pages === 1, `Expected 1 page, got ${pages}`);
  assert(text.includes("Quarterly Revenue Dashboard"), "Missing HTML heading");
  assert(text.includes("Q1-2026"), "Missing SVG <text> Q1-2026");
  assert(text.includes("Q4-2026"), "Missing SVG <text> Q4-2026");
  assert(text.includes("Annual Growth"), "Missing SVG <text> title");
  assert(text.includes("+42%"), "Missing SVG <tspan> text");
});

Deno.test("renders <img src='data:image/svg+xml,...'> (UTF-8 and base64) plus CSS sizing and currentColor", async () => {
  const utf8Svg = encodeURIComponent(
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 120 40"><rect width="120" height="40" rx="6" fill="#0ea5e9"/><text x="60" y="25" text-anchor="middle" font-size="14" fill="#ffffff">UTF8-BADGE</text></svg>`,
  );
  const rawBase64Svg =
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 120 40"><rect width="120" height="40" rx="6" fill="#10b981"/><text x="60" y="25" text-anchor="middle" font-size="14" fill="#ffffff">B64-BADGE</text></svg>`;
  const base64Svg = btoa(rawBase64Svg);
  const bgSvg = encodeURIComponent(
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 48"><rect width="200" height="48" fill="#fef3c7"/><circle cx="24" cy="24" r="12" fill="#f59e0b"/></svg>`,
  );

  const html = `<!doctype html>
  <html>
    <head>
      <style>
        body { font-family: sans-serif; margin: 24px; }
        .row { display: flex; gap: 16px; align-items: center; margin-bottom: 16px; }
        .tinted-icon { color: #dc2626; width: 40px; }
        .svg-bg {
          width: 200px;
          height: 48px;
          display: flex;
          align-items: center;
          padding-left: 48px;
          background-image: url("data:image/svg+xml;charset=utf-8,${bgSvg}");
        }
      </style>
    </head>
    <body>
      <div class="row">
        <img src="data:image/svg+xml;utf8,${utf8Svg}" alt="UTF-8 SVG badge" style="width: 120px; height: 40px;" />
        <img src="data:image/svg+xml;base64,${base64Svg}" alt="Base64 SVG badge" style="width: 120px; height: 40px;" />
        <svg class="tinted-icon" viewBox="0 0 24 24" xmlns="http://www.w3.org/2000/svg">
          <path d="M12 2a10 10 0 1010 10A10 10 0 0012 2zm1 15h-2v-2h2zm0-4h-2V7h2z" fill="currentColor" />
        </svg>
      </div>
      <div class="svg-bg">SVG Background Card</div>
    </body>
  </html>`;

  const bytes = await pdf(html, { format: "A4", printBackground: true });
  assert(bytes.length > 1500, "Expected valid PDF bytes");

  const { text, pages } = await extractPdfTextAndPages(bytes);
  assert(pages === 1, `Expected 1 page, got ${pages}`);
  assert(text.includes("UTF8-BADGE"), "Missing UTF-8 data URI SVG text");
  assert(text.includes("B64-BADGE"), "Missing Base64 data URI SVG text");
  assert(
    text.includes("SVG Background Card"),
    "Missing SVG background card text",
  );
});
