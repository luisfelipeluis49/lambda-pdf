import { pdf } from "../mod.ts";

function assert(cond: unknown, msg?: string): asserts cond {
  if (!cond) throw new Error(msg ?? "Assertion failed");
}

// Valid 4x4 sky-blue PNG (base64 data URI) for raster background-image tests.
const TINY_PNG_DATA_URI =
  "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAQAAAAECAYAAACp8Z5+AAAAEklEQVR4nGOw2PvjPzJmIF0AACGeLsGnf+S4AAAAAElFTkSuQmCC";

async function extractPdfInfoAndPerPageText(
  bytes: Uint8Array,
): Promise<{ pages: number; fullText: string; pageTexts: string[] }> {
  const tmpPath = await Deno.makeTempFile({ suffix: ".pdf" });
  try {
    await Deno.writeFile(tmpPath, bytes);
    const infoRes = await new Deno.Command("pdfinfo", { args: [tmpPath] })
      .output();
    const info = new TextDecoder().decode(infoRes.stdout);
    const pagesMatch = info.match(/Pages:\s+(\d+)/);
    const pages = pagesMatch ? Number(pagesMatch[1]) : 0;

    const fullRes = await new Deno.Command("pdftotext", {
      args: [tmpPath, "-"],
    }).output();
    const fullText = new TextDecoder().decode(fullRes.stdout);

    const pageTexts: string[] = [];
    for (let p = 1; p <= pages; p++) {
      const pRes = await new Deno.Command("pdftotext", {
        args: ["-f", String(p), "-l", String(p), tmpPath, "-"],
      }).output();
      pageTexts.push(new TextDecoder().decode(pRes.stdout));
    }

    return { pages, fullText, pageTexts };
  } finally {
    await Deno.remove(tmpPath).catch(() => {});
  }
}

Deno.test("v0.5.0: ::before and ::after pseudo-elements with strings, attr(), badges, and suppression", async () => {
  const html = `<!doctype html>
  <html>
    <head>
      <style>
        body { font-family: sans-serif; font-size: 13px; margin: 24px; }
        .callout::before {
          content: "NOTE: ";
          font-weight: bold;
          color: #b91c1c;
        }
        .callout:after {
          content: " [" attr(data-tag) "]";
          color: #1d4ed8;
        }
        .pill-host::before {
          content: "NEW";
          display: inline-block;
          background: #2563eb;
          color: #ffffff;
          padding: 2px 8px;
          border: 1px solid #1e40af;
          border-radius: 6px;
          margin-right: 8px;
          font-size: 11px;
          font-weight: bold;
        }
        .card::after {
          content: "Generated block footer";
          display: block;
          margin-top: 6px;
          padding: 4px 8px;
          background: #f1f5f9;
          border-top: 1px solid #cbd5e1;
        }
        .suppressed::before { content: "SHOULD-NOT-APPEAR"; }
        .suppressed::before { content: none; }
        .suppressed::after { content: normal; }
        .dot::before {
          content: "";
          display: inline-block;
          width: 10px;
          height: 10px;
          background: #16a34a;
          border-radius: 5px;
          margin-right: 6px;
        }
      </style>
    </head>
    <body>
      <p class="callout" data-tag="v0.5.0">Pseudo content works inline</p>
      <div class="pill-host">Inline-block badge title</div>
      <div class="card">Main card body</div>
      <p class="suppressed">Only real text here</p>
      <div class="dot">Green status indicator</div>
    </body>
  </html>`;

  const bytes = await pdf(html, { format: "A4", printBackground: true });
  assert(bytes.length > 1000, "Expected valid PDF bytes");

  const { pages, fullText } = await extractPdfInfoAndPerPageText(bytes);
  assert(pages === 1, `Expected 1 page, got ${pages}`);
  assert(fullText.includes("NOTE:"), "Missing ::before inline text");
  assert(
    fullText.includes("Pseudo content works inline"),
    "Missing host text",
  );
  assert(fullText.includes("[v0.5.0]"), "Missing :after attr(data-tag) text");
  assert(fullText.includes("NEW"), "Missing inline-block ::before badge text");
  assert(
    fullText.includes("Inline-block badge title"),
    "Missing pill-host text",
  );
  assert(
    fullText.includes("Generated block footer"),
    "Missing block ::after text",
  );
  assert(
    !fullText.includes("SHOULD-NOT-APPEAR"),
    "content: none should suppress ::before text",
  );
  assert(
    fullText.includes("Green status indicator"),
    "Missing dot host text",
  );
});

Deno.test("v0.5.0: HTML table rowspan with occupancy grid, height extension, and safe clamping", async () => {
  const html = `<!doctype html>
  <html>
    <head>
      <style>
        body { font-family: sans-serif; font-size: 12px; margin: 24px; }
        table { width: 100%; border-collapse: collapse; margin-bottom: 18px; }
        th, td { border: 1px solid #94a3b8; padding: 6px 8px; }
        th { background: #e2e8f0; }
        tr:nth-child(even) { background: #f8fafc; }
        .tall-span { background: #dbeafe; vertical-align: middle; }
      </style>
    </head>
    <body>
      <table>
        <thead>
          <tr>
            <th rowspan="2" style="width: 40%;">Region</th>
            <th colspan="2">Quarterly Metrics</th>
          </tr>
          <tr>
            <th style="width: 30%;">Q1</th>
            <th style="width: 30%;">Q2</th>
          </tr>
        </thead>
        <tbody>
          <tr>
            <td rowspan="3" class="tall-span">North America<br/>Extended Summary<br/>Line Three<br/>Line Four<br/>Line Five</td>
            <td>100</td>
            <td>120</td>
          </tr>
          <tr>
            <td colspan="2">Mid-Year Adjustment</td>
          </tr>
          <tr>
            <td>140</td>
            <td>160</td>
          </tr>
          <tr>
            <td rowspan="0">Clamped Zero Span</td>
            <td>200</td>
            <td>210</td>
          </tr>
          <tr>
            <td>220</td>
            <td>230</td>
          </tr>
        </tbody>
      </table>
      <table>
        <tr>
          <td rowspan="999999">Oversized Rowspan Safe</td>
          <td>Normal Cell</td>
        </tr>
      </table>
    </body>
  </html>`;

  const bytes = await pdf(html, { format: "A4", printBackground: true });
  assert(bytes.length > 1200, "Expected valid PDF bytes");

  const { pages, fullText } = await extractPdfInfoAndPerPageText(bytes);
  assert(pages === 1, `Expected 1 page, got ${pages}`);
  const normalized = fullText.replace(/\s+/g, " ");
  for (
    const token of [
      "Region",
      "Quarterly Metrics",
      "Q1",
      "Q2",
      "North America",
      "Mid-Year Adjustment",
      "Clamped Zero Span",
      "230",
      "Oversized Rowspan Safe",
      "Normal Cell",
    ]
  ) {
    assert(
      normalized.includes(token),
      `Missing expected table text "${token}" in PDF`,
    );
  }
});

Deno.test("v0.5.0: position: fixed repeats on EVERY paginated page", async () => {
  const sections = Array.from(
    { length: 3 },
    (_, i) =>
      `<div class="page-block"><h2>Chapter ${
        i + 1
      }</h2><p>Body paragraph for chapter ${i + 1}.</p></div>`,
  ).join("\n");

  const html = `<!doctype html>
  <html>
    <head>
      <style>
        body { font-family: sans-serif; margin: 0; }
        .watermark-badge {
          position: fixed;
          top: 10px;
          right: 12px;
          padding: 4px 10px;
          background: #fee2e2;
          color: #991b1b;
          border: 1px solid #f87171;
          border-radius: 4px;
          font-size: 11px;
          font-weight: bold;
        }
        .fixed-footer-bar {
          position: fixed;
          bottom: 8px;
          left: 12px;
          font-size: 10px;
          color: #475569;
        }
        .page-block {
          break-after: page;
          padding-top: 60px;
        }
        .page-block:last-child {
          break-after: auto;
        }
      </style>
    </head>
    <body>
      <div class="watermark-badge">CONFIDENTIAL-STAMP</div>
      <div class="fixed-footer-bar">FIXED-FOOTER-MARKER</div>
      ${sections}
    </body>
  </html>`;

  const bytes = await pdf(html, {
    format: "A4",
    printBackground: true,
    margin: { top: "24px", right: "24px", bottom: "24px", left: "24px" },
  });
  assert(bytes.length > 1500, "Expected valid PDF bytes");

  const { pages, pageTexts } = await extractPdfInfoAndPerPageText(bytes);
  assert(pages === 3, `Expected 3 pages, got ${pages}`);

  for (let i = 0; i < pages; i++) {
    assert(
      pageTexts[i].includes("CONFIDENTIAL-STAMP"),
      `Page ${i + 1} missing fixed watermark badge`,
    );
    assert(
      pageTexts[i].includes("FIXED-FOOTER-MARKER"),
      `Page ${i + 1} missing fixed bottom bar`,
    );
    assert(
      pageTexts[i].includes(`Chapter ${i + 1}`),
      `Page ${i + 1} missing Chapter ${i + 1}`,
    );
  }
});

Deno.test("v0.5.0: break-after: avoid moves heading to page 2 with its following paragraph", async () => {
  // Page height = 400px, margins = 20px -> usable page content height = 360px.
  // Spacer = 324px, heading ~ 24px (fits on page 1 at [324..348]), margin 8px -> [356],
  // paragraph line 1 = 24px ([356..380], overflows 360px!).
  // With `break-after: avoid`, the heading MUST move to page 2 together with its paragraph!
  const html = `<!doctype html>
  <html>
    <head>
      <style>
        body { font-family: sans-serif; margin: 0; font-size: 14px; line-height: 1.4; }
        .spacer { height: 324px; }
        .section-heading {
          margin: 0 0 8px 0;
          font-size: 20px;
          font-weight: bold;
          break-after: avoid;
          page-break-after: avoid;
        }
        .lead-para {
          margin: 0;
          line-height: 24px;
        }
      </style>
    </head>
    <body>
      <div class="spacer">Page One Intro Content</div>
      <div class="section-heading">ORPHAN-GUARD-HEADING</div>
      <p class="lead-para">FOLLOWING-PARAGRAPH-LINE-ONE that must stay attached to its heading on page two without splitting across pages.</p>
    </body>
  </html>`;

  const bytes = await pdf(html, {
    width: "500px",
    height: "400px",
    margin: { top: "20px", right: "20px", bottom: "20px", left: "20px" },
  });
  assert(bytes.length > 1000, "Expected valid PDF bytes");

  const { pages, pageTexts } = await extractPdfInfoAndPerPageText(bytes);
  assert(pages === 2, `Expected 2 pages, got ${pages}`);
  assert(
    pageTexts[0].includes("Page One Intro Content"),
    "Page 1 missing intro content",
  );
  assert(
    !pageTexts[0].includes("ORPHAN-GUARD-HEADING"),
    `Heading was orphaned on page 1! Page 1 text:\n${pageTexts[0]}`,
  );
  assert(
    pageTexts[1].includes("ORPHAN-GUARD-HEADING"),
    "Page 2 missing moved heading",
  );
  assert(
    pageTexts[1].includes("FOLLOWING-PARAGRAPH-LINE-ONE"),
    "Page 2 missing following paragraph",
  );
});

Deno.test("v0.5.0: radial-gradient + background-size/position/repeat on raster and SVG images", async () => {
  const svgBg = encodeURIComponent(
    `<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><circle cx="12" cy="12" r="10" fill="#3b82f6"/></svg>`,
  );

  const html = `<!doctype html>
  <html>
    <head>
      <style>
        body { font-family: sans-serif; margin: 24px; font-size: 13px; }
        .box {
          width: 240px;
          height: 90px;
          margin-bottom: 14px;
          padding: 12px;
          border-radius: 10px;
          border: 1px solid #cbd5e1;
          color: #ffffff;
          font-weight: bold;
        }
        .rad-circle {
          background-image: radial-gradient(circle at 25% 35%, #60a5fa 0%, #1d4ed8 60%, #0f172a 100%);
        }
        .rad-ellipse {
          background: radial-gradient(ellipse closest-side at center, #f59e0b, #b91c1c);
        }
        .lin-intact {
          background: linear-gradient(135deg, #059669, #0f766e);
        }
        .raster-cover {
          background-image: url("${TINY_PNG_DATA_URI}");
          background-size: cover;
          background-position: center;
          background-repeat: no-repeat;
          color: #0f172a;
        }
        .raster-shorthand {
          background: #f8fafc url("${TINY_PNG_DATA_URI}") right bottom / 48px 32px no-repeat;
          color: #0f172a;
        }
        .svg-repeat-x {
          background-image: url("data:image/svg+xml;utf8,${svgBg}");
          background-size: 24px 24px;
          background-position: left center;
          background-repeat: repeat-x;
          color: #0f172a;
        }
      </style>
    </head>
    <body>
      <div class="box rad-circle">Radial Circle Gradient</div>
      <div class="box rad-ellipse">Radial Ellipse Gradient</div>
      <div class="box lin-intact">Linear Gradient Intact</div>
      <div class="box raster-cover">Raster Cover Center</div>
      <div class="box raster-shorthand">Raster Explicit Right Bottom</div>
      <div class="box svg-repeat-x">SVG Repeat-X Background</div>
    </body>
  </html>`;

  const bytes = await pdf(html, { format: "A4", printBackground: true });
  assert(bytes.length > 2000, "Expected valid PDF bytes with gradients/images");

  const { pages, fullText } = await extractPdfInfoAndPerPageText(bytes);
  assert(pages === 1, `Expected 1 page, got ${pages}`);
  for (
    const label of [
      "Radial Circle Gradient",
      "Radial Ellipse Gradient",
      "Linear Gradient Intact",
      "Raster Cover Center",
      "Raster Explicit Right Bottom",
      "SVG Repeat-X Background",
    ]
  ) {
    assert(fullText.includes(label), `Missing box label "${label}"`);
  }
});
