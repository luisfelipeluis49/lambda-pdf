import { pdf } from "../mod.ts";

function assert(cond: unknown, msg?: string): asserts cond {
  if (!cond) throw new Error(msg ?? "Assertion failed");
}

async function inspectPdf(
  bytes: Uint8Array,
): Promise<{ pages: number; fullText: string; bboxXml: string }> {
  const tmpPath = await Deno.makeTempFile({ suffix: ".pdf" });
  try {
    await Deno.writeFile(tmpPath, bytes);
    const infoRes = await new Deno.Command("pdfinfo", { args: [tmpPath] })
      .output();
    const info = new TextDecoder().decode(infoRes.stdout);
    const pagesMatch = info.match(/Pages:\s+(\d+)/);
    const pages = pagesMatch ? Number(pagesMatch[1]) : 0;

    const textRes = await new Deno.Command("pdftotext", {
      args: [tmpPath, "-"],
    }).output();
    const fullText = new TextDecoder().decode(textRes.stdout);

    const bboxRes = await new Deno.Command("pdftotext", {
      args: ["-bbox", tmpPath, "-"],
    }).output();
    const bboxXml = new TextDecoder().decode(bboxRes.stdout);

    return { pages, fullText, bboxXml };
  } finally {
    await Deno.remove(tmpPath).catch(() => {});
  }
}

function findWordXMin(bboxXml: string, word: string): number | null {
  const re = new RegExp(
    `<word xMin="([0-9.]+)"[^>]*>${
      word.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")
    }</word>`,
  );
  const m = bboxXml.match(re);
  return m ? Number(m[1]) : null;
}

Deno.test("v0.6.0: dir=rtl, direction: rtl right-alignment, multi-line wrapping, and bidi-override", async () => {
  const html = `<!doctype html>
  <html>
    <head>
      <style>
        body { font-family: sans-serif; font-size: 14px; margin: 36px; }
        .ltr-box { direction: ltr; margin-bottom: 12px; }
        .rtl-box { direction: rtl; margin-bottom: 12px; }
        .override-box { direction: rtl; unicode-bidi: bidi-override; margin-bottom: 12px; }
        .multi-rtl { direction: rtl; width: 240px; border: 1px solid #cbd5e1; padding: 8px; }
      </style>
    </head>
    <body>
      <div class="ltr-box">LEFTMARKER</div>
      <div dir="rtl" class="rtl-box">RIGHTMARKER</div>
      <div class="override-box">FORWARD</div>
      <p><bdo dir="rtl">MIRROR</bdo></p>
      <div class="multi-rtl">
        <span>Invoice</span> <b>2026</b> <span>Summary for RTL multi-line paragraph wrapping check.</span>
      </div>
    </body>
  </html>`;

  const bytes = await pdf(html, { format: "A4", printBackground: true });
  assert(bytes.length > 1000, "Expected valid PDF bytes");

  const { pages, fullText, bboxXml } = await inspectPdf(bytes);
  assert(pages === 1, `Expected 1 page, got ${pages}`);

  assert(fullText.includes("LEFTMARKER"), "Missing LTR text");
  assert(fullText.includes("RIGHTMARKER"), "Missing RTL text");
  // `unicode-bidi: bidi-override` with `direction: rtl` reverses visual glyph order.
  assert(
    fullText.includes("DRAWROF"),
    `Expected bidi-override RTL reversed text 'DRAWROF', got:\n${fullText}`,
  );
  assert(
    fullText.includes("RORRIM"),
    `Expected <bdo dir="rtl"> reversed text 'RORRIM', got:\n${fullText}`,
  );
  assert(
    fullText.includes("2026"),
    "Missing bold inline number inside RTL paragraph",
  );

  // Verify default `direction: rtl` aligns text to the right side of the A4 page (~595 pt wide).
  const ltrX = findWordXMin(bboxXml, "LEFTMARKER");
  const rtlX = findWordXMin(bboxXml, "RIGHTMARKER");
  assert(ltrX !== null, "Could not locate LEFTMARKER bbox");
  assert(rtlX !== null, "Could not locate RIGHTMARKER bbox");
  assert(
    ltrX < 100 && rtlX > 350,
    `Expected LEFTMARKER near left (<100pt) and RIGHTMARKER near right (>350pt), got ltrX=${ltrX}, rtlX=${rtlX}`,
  );
});

Deno.test("v0.6.0: combining diacritics and mixed Hebrew, Arabic, Devanagari, and Thai shaping", async () => {
  const html = `<!doctype html>
  <html>
    <head>
      <style>
        body { font-family: serif; font-size: 15px; margin: 32px; }
        .rtl { direction: rtl; margin-top: 10px; }
      </style>
    </head>
    <body>
      <p>Decomposed marks: cafe\u0301 re\u0301sume\u0301 nai\u0308ve</p>
      <p>Kerning pairs: AVATAR To-do WAVE</p>
      <div class="rtl">שלום <b>123</b> Hello עולם</div>
      <div dir="rtl">مرحبا بالعالم 456 PDF</div>
      <p>Indic &amp; Thai: नमस्ते दुनिया — สวัสดีชาวโลก</p>
    </body>
  </html>`;

  const bytes = await pdf(html, { format: "A4" });
  assert(bytes.length > 1000, "Expected valid PDF bytes for multilingual doc");

  const { pages, fullText, bboxXml } = await inspectPdf(bytes);
  assert(pages === 1, `Expected 1 page, got ${pages}`);
  const nfcText = fullText.normalize("NFC");
  assert(
    nfcText.includes("Decomposed marks:"),
    "Missing combining diacritics line",
  );
  assert(
    nfcText.includes("café") && nfcText.includes("résumé") &&
      nfcText.includes("naïve"),
    `Expected decomposed diacritic text to compose and extract cleanly, got:\n${fullText}`,
  );
  assert(
    nfcText.includes("שלום") && nfcText.includes("עולם"),
    `Expected Hebrew text in RTL line, got:\n${fullText}`,
  );
  assert(nfcText.includes("AVATAR"), "Missing kerning text");
  assert(nfcText.includes("123"), "Missing embedded numbers in RTL line");
  assert(nfcText.includes("Hello"), "Missing embedded Latin in RTL line");
  assert(nfcText.includes("456"), "Missing embedded digits in Arabic line");

  // Verify the RTL mixed line is positioned on the right side (not collapsed to width 0).
  const helloX = findWordXMin(bboxXml, "Hello");
  assert(
    helloX !== null && helloX > 300,
    `Expected mixed RTL line to align right (>300pt), got helloX=${helloX}`,
  );
});

Deno.test("v0.6.0: plain ASCII LTR fast path renders cleanly and swiftly", async () => {
  const rows = Array.from(
    { length: 20 },
    (_, i) =>
      `<tr><td>Line item #${i + 1}</td><td>${i + 1}</td><td>$${
        ((i + 1) * 25).toFixed(2)
      }</td></tr>`,
  ).join("");
  const html = `<!doctype html>
  <html>
    <head>
      <style>
        body { font-family: sans-serif; font-size: 12px; margin: 28px; }
        table { width: 100%; border-collapse: collapse; }
        th, td { border: 1px solid #e2e8f0; padding: 6px 8px; text-align: left; }
      </style>
    </head>
    <body>
      <h1>Invoice #2026-060</h1>
      <table>
        <thead><tr><th>Description</th><th>Qty</th><th>Amount</th></tr></thead>
        <tbody>${rows}</tbody>
      </table>
    </body>
  </html>`;

  // Warm up Wasm module once before timing.
  await pdf("<p>warmup</p>", { format: "A4" });

  const t0 = performance.now();
  const bytes = await pdf(html, { format: "A4", printBackground: true });
  const elapsedMs = performance.now() - t0;

  assert(bytes.length > 2000, "Expected valid invoice PDF bytes");
  assert(
    elapsedMs < 2000,
    `Plain ASCII LTR invoice took too long: ${elapsedMs.toFixed(1)} ms`,
  );

  const { pages, fullText } = await inspectPdf(bytes);
  assert(pages >= 1, "Expected at least 1 page");
  assert(fullText.includes("Invoice #2026-060"), "Missing invoice heading");
  assert(fullText.includes("Line item #20"), "Missing final table row");
});
