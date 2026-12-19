import puppeteer, { pdf } from "../mod.ts";
import {
  ADVERSARIAL_CASES,
  COMPLEXITY_FIXTURES,
  getFixtureById,
  TIER1_THERMAL_SHIPPING_LABEL,
  TIER2_BUSINESS_INVOICE,
  TIER3_MODERN_RESUME,
  TIER4_FINANCIAL_LEDGER,
  TIER5_EXECUTIVE_REPORT,
  TIER6_STRESS_MEGADOC,
} from "../benchmarks/fixtures/index.ts";

function assert(cond: unknown, msg?: string): asserts cond {
  if (!cond) throw new Error(msg ?? "Assertion failed");
}

interface PdfInspection {
  readonly info: string;
  readonly text: string;
  readonly pages: number;
  readonly widthPt: number;
  readonly heightPt: number;
  readonly rawAscii: string;
}

async function inspectPdf(bytes: Uint8Array): Promise<PdfInspection> {
  const rawAscii = new TextDecoder("latin1").decode(bytes);
  assert(rawAscii.startsWith("%PDF-"), "Missing %PDF- header");
  assert(rawAscii.includes("%%EOF"), "Missing %%EOF trailer");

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
    const sizeMatch = info.match(/Page size:\s+([\d.]+)\s+x\s+([\d.]+)\s+pts/);
    return {
      info,
      text,
      pages: pagesMatch ? Number(pagesMatch[1]) : 0,
      widthPt: sizeMatch ? Number(sizeMatch[1]) : 0,
      heightPt: sizeMatch ? Number(sizeMatch[2]) : 0,
      rawAscii,
    };
  } finally {
    await Deno.remove(tmpPath).catch(() => {});
  }
}

Deno.test("fixture registry exports all 6 tiers in order", () => {
  assert(
    COMPLEXITY_FIXTURES.length === 6,
    `Expected 6 fixtures, got ${COMPLEXITY_FIXTURES.length}`,
  );
  for (let i = 0; i < 6; i++) {
    assert(
      COMPLEXITY_FIXTURES[i].tier === i + 1,
      `Fixture ${i} has unexpected tier ${COMPLEXITY_FIXTURES[i].tier}`,
    );
    assert(
      getFixtureById(COMPLEXITY_FIXTURES[i].id) === COMPLEXITY_FIXTURES[i],
      `getFixtureById failed for ${COMPLEXITY_FIXTURES[i].id}`,
    );
  }
});

Deno.test("Tier 1: thermal parcel shipping label (100mm x 150mm, barcode PNG)", async () => {
  const f = TIER1_THERMAL_SHIPPING_LABEL;
  const bytes = await pdf(f.html, f.pdfOptions);
  const res = await inspectPdf(bytes);

  assert(
    res.pages >= f.expectedMinPages && res.pages <= f.expectedMaxPages,
    `Expected ${f.expectedMinPages}..${f.expectedMaxPages} pages, got ${res.pages}`,
  );
  // 100mm = 283.46pt, 150mm = 425.20pt
  assert(
    Math.abs(res.widthPt - 283.46) < 2.5 &&
      Math.abs(res.heightPt - 425.2) < 2.5,
    `Unexpected thermal label size: ${res.widthPt} x ${res.heightPt} pts`,
  );
  assert(
    res.text.includes("LP-9400-1118-9922-3847-10"),
    "Missing tracking ID",
  );
  assert(res.text.includes("ZONE 4B / EXPRESS"), "Missing routing zone");
  assert(
    res.rawAscii.includes("/Subtype /Image"),
    "Expected embedded barcode PNG image XObject",
  );
});

Deno.test("Tier 2: styled business invoice (A4, grid, logo PNG, link, header/footer)", async () => {
  const f = TIER2_BUSINESS_INVOICE;
  const bytes = await pdf(f.html, f.pdfOptions);
  const res = await inspectPdf(bytes);

  assert(
    res.pages >= f.expectedMinPages && res.pages <= f.expectedMaxPages,
    `Expected ${f.expectedMinPages}..${f.expectedMaxPages} pages, got ${res.pages}`,
  );
  // A4 portrait ~595.28 x 841.89 pts
  assert(
    Math.abs(res.widthPt - 595.28) < 2.5 &&
      Math.abs(res.heightPt - 841.89) < 2.5,
    `Unexpected A4 size: ${res.widthPt} x ${res.heightPt} pts`,
  );
  assert(res.text.includes("CloudScale Systems Inc."), "Missing brand title");
  assert(res.text.includes("INV-2026-0842"), "Missing invoice number");
  assert(res.text.includes("Grand Total"), "Missing grand total row");
  assert(res.text.includes("Page 1 of"), "Missing running footer page number");
  assert(
    res.rawAscii.includes("https://jsr.io/@pdfs/lambda-pdf"),
    "Missing clickable external URI annotation",
  );
  assert(
    res.rawAscii.includes("/Subtype /Image"),
    "Expected embedded brand logo PNG",
  );
});

Deno.test("Tier 3: modern 2-column resume & @media print vs screen toggle", async () => {
  const f = TIER3_MODERN_RESUME;

  // Print mode (default)
  const browser = await puppeteer.launch();
  try {
    const page = await browser.newPage();
    await page.setContent(f.html);

    await page.emulateMediaType("print");
    const printBytes = await page.pdf(f.pdfOptions);
    const printRes = await inspectPdf(printBytes);

    assert(
      printRes.pages >= f.expectedMinPages &&
        printRes.pages <= f.expectedMaxPages,
      `Expected ${f.expectedMinPages}..${f.expectedMaxPages} pages, got ${printRes.pages}`,
    );
    // Letter portrait ~612 x 792 pts
    assert(
      Math.abs(printRes.widthPt - 612) < 2.5 &&
        Math.abs(printRes.heightPt - 792) < 2.5,
      `Unexpected Letter size: ${printRes.widthPt} x ${printRes.heightPt} pts`,
    );
    assert(printRes.text.includes("Maya Lin"), "Missing candidate name");
    assert(
      !printRes.text.includes("SCREEN_PREVIEW_TOOLBAR"),
      "Expected .screen-only-toolbar to be hidden under @media print",
    );

    // Screen mode
    await page.emulateMediaType("screen");
    const screenBytes = await page.pdf(f.pdfOptions);
    const screenRes = await inspectPdf(screenBytes);
    assert(
      screenRes.text.includes("SCREEN_PREVIEW_TOOLBAR"),
      "Expected .screen-only-toolbar to be visible under @media screen",
    );
  } finally {
    await browser.close();
  }
});

Deno.test("Tier 4: A4 landscape financial ledger (180 rows, repeating thead, pageRanges)", async () => {
  const f = TIER4_FINANCIAL_LEDGER;
  const bytes = await pdf(f.html, f.pdfOptions);
  const res = await inspectPdf(bytes);

  assert(
    res.pages >= f.expectedMinPages && res.pages <= f.expectedMaxPages,
    `Expected ${f.expectedMinPages}..${f.expectedMaxPages} pages, got ${res.pages}`,
  );
  // A4 landscape ~841.89 x 595.28 pts
  assert(
    Math.abs(res.widthPt - 841.89) < 2.5 &&
      Math.abs(res.heightPt - 595.28) < 2.5,
    `Unexpected A4 landscape size: ${res.widthPt} x ${res.heightPt} pts`,
  );
  assert(res.text.includes("TXN-2026-0001"), "Missing first transaction");
  assert(res.text.includes("TXN-2026-0180"), "Missing 180th transaction");
  assert(
    res.text.includes("Q1 2026 Quarterly Subtotal"),
    "Missing Q1 subtotal",
  );
  assert(
    res.text.includes("Q4 2026 Quarterly Subtotal"),
    "Missing Q4 subtotal",
  );

  const headerOccurrences = (res.text.match(/LEDGER_COL_TXN/g) ?? []).length;
  assert(
    headerOccurrences >= res.pages,
    `Expected repeating thead on every page (>=${res.pages}), found ${headerOccurrences}`,
  );

  // Verify pageRanges subsetting on Tier 4
  const rangeBytes = await pdf(f.html, {
    ...f.pdfOptions,
    pageRanges: "1-2, 4",
  });
  const rangeRes = await inspectPdf(rangeBytes);
  assert(
    rangeRes.pages === 3,
    `Expected pageRanges "1-2, 4" to emit 3 pages, got ${rangeRes.pages}`,
  );
});

Deno.test("Tier 5: multi-section executive report (@page A4 override, outline, tagged, internal links, charts)", async () => {
  const f = TIER5_EXECUTIVE_REPORT;
  const bytes = await pdf(f.html, f.pdfOptions);
  const res = await inspectPdf(bytes);

  assert(
    res.pages >= f.expectedMinPages && res.pages <= f.expectedMaxPages,
    `Expected ${f.expectedMinPages}..${f.expectedMaxPages} pages, got ${res.pages}`,
  );
  // @page { size: A4 } + preferCSSPageSize: true MUST override format: "Letter" (612x792)
  assert(
    Math.abs(res.widthPt - 595.28) < 2.5 &&
      Math.abs(res.heightPt - 841.89) < 2.5,
    `Expected @page A4 override (595x842), got ${res.widthPt} x ${res.heightPt} pts`,
  );
  assert(
    res.rawAscii.includes("/Outlines"),
    "Expected PDF outline/bookmarks tree",
  );
  assert(
    res.rawAscii.includes("/StructTreeRoot"),
    "Expected PDF/UA structure tree (tagged: true)",
  );
  assert(
    res.rawAscii.includes("ch-1") && res.rawAscii.includes("ch-6"),
    "Expected internal named destinations ch-1..ch-6",
  );
  assert(
    res.rawAscii.includes("/Subtype /Image"),
    "Expected embedded procedural PNG bar charts",
  );
  assert(
    res.text.includes("Executive Summary & Serverless Mandate"),
    "Missing Chapter 1 title",
  );
  assert(
    res.text.includes("Migration Roadmap & Governance"),
    "Missing Chapter 6 title",
  );
});

Deno.test("Tier 6: 50+ page stress mega-document (260 structured cards)", async () => {
  const f = TIER6_STRESS_MEGADOC;
  const bytes = await pdf(f.html, f.pdfOptions);
  const res = await inspectPdf(bytes);

  assert(
    res.pages >= f.expectedMinPages && res.pages <= f.expectedMaxPages,
    `Expected ${f.expectedMinPages}..${f.expectedMaxPages} pages, got ${res.pages}`,
  );
  assert(res.text.includes("STRESS_RECORD_001"), "Missing first stress record");
  assert(res.text.includes("STRESS_RECORD_260"), "Missing 260th stress record");
});

Deno.test("Adversarial cases: deepDom, malformedHtml, multibyteUtf8, extremeColspan", async () => {
  // 1. 600-level deep DOM (tests MAX_DOM_DEPTH = 512 guard)
  const deepBytes = await pdf(ADVERSARIAL_CASES.deepDom, { format: "A4" });
  const deepRes = await inspectPdf(deepBytes);
  assert(deepRes.pages >= 1, "deepDom should render at least 1 page");
  assert(
    deepRes.text.includes("Deep DOM Guard Test"),
    "deepDom missing heading",
  );

  // 2. Malformed HTML & invalid CSS
  const malBytes = await pdf(ADVERSARIAL_CASES.malformedHtml, { format: "A4" });
  const malRes = await inspectPdf(malBytes);
  assert(malRes.pages >= 1, "malformedHtml should render at least 1 page");
  assert(
    malRes.text.includes("MALFORMED_RECOVERY_OK"),
    "malformedHtml missing heading",
  );
  assert(
    malRes.text.includes("TRAILING_TEXT_SURVIVED"),
    "malformedHtml missing trailing text",
  );

  // 3. Multibyte UTF-8 including offsets 5 & 9
  const utf8Bytes = await pdf(ADVERSARIAL_CASES.multibyteUtf8, {
    format: "A4",
  });
  const utf8Res = await inspectPdf(utf8Bytes);
  assert(utf8Res.pages >= 1, "multibyteUtf8 should render at least 1 page");
  assert(
    utf8Res.text.includes("UTF8_BOUNDARY_TEST"),
    "multibyteUtf8 missing heading",
  );
  assert(
    utf8Res.text.includes("OFFSET_FIVE") &&
      utf8Res.text.includes("OFFSET_NINE"),
    "multibyteUtf8 missing offset test markers",
  );

  // 4. Extreme colspan + headerless multi-page table
  const colBytes = await pdf(ADVERSARIAL_CASES.extremeColspan, {
    format: "A4",
    margin: { top: "14mm", right: "14mm", bottom: "14mm", left: "14mm" },
  });
  const colRes = await inspectPdf(colBytes);
  assert(
    colRes.pages >= 2,
    `extremeColspan headerless table should span >=2 pages, got ${colRes.pages}`,
  );
  assert(
    colRes.text.includes("EXTREME_COLSPAN_CELL"),
    "extremeColspan missing colspan cell text",
  );
  assert(
    colRes.text.includes("HEADLESS_ROW_01") &&
      colRes.text.includes("HEADLESS_ROW_65"),
    "extremeColspan missing first/last headerless rows",
  );
});

Deno.test("Scale option: scale 0.5 vs scale 1.8 changes page density cleanly", async () => {
  const f = TIER2_BUSINESS_INVOICE;
  const smallBytes = await pdf(f.html, { ...f.pdfOptions, scale: 0.5 });
  const largeBytes = await pdf(f.html, { ...f.pdfOptions, scale: 1.8 });

  const smallRes = await inspectPdf(smallBytes);
  const largeRes = await inspectPdf(largeBytes);

  assert(
    smallRes.pages === 1,
    `Expected scale 0.5 invoice to fit on 1 page, got ${smallRes.pages}`,
  );
  assert(
    largeRes.pages > smallRes.pages,
    `Expected scale 1.8 (${largeRes.pages} pages) > scale 0.5 (${smallRes.pages} pages)`,
  );
});

Deno.test("Concurrency burst: 12 parallel mixed-tier renders produce deterministic byte lengths", async () => {
  // 4 distinct fixtures x 3 copies each = 12 concurrent renders
  const batch = [
    TIER1_THERMAL_SHIPPING_LABEL,
    TIER2_BUSINESS_INVOICE,
    TIER3_MODERN_RESUME,
    TIER4_FINANCIAL_LEDGER,
    TIER1_THERMAL_SHIPPING_LABEL,
    TIER2_BUSINESS_INVOICE,
    TIER3_MODERN_RESUME,
    TIER4_FINANCIAL_LEDGER,
    TIER1_THERMAL_SHIPPING_LABEL,
    TIER2_BUSINESS_INVOICE,
    TIER3_MODERN_RESUME,
    TIER4_FINANCIAL_LEDGER,
  ];

  const results = await Promise.all(
    batch.map((f) => pdf(f.html, f.pdfOptions)),
  );
  assert(results.length === 12, "Expected 12 rendered PDFs");

  for (let i = 0; i < 4; i++) {
    const lenA = results[i].byteLength;
    const lenB = results[i + 4].byteLength;
    const lenC = results[i + 8].byteLength;
    assert(lenA > 1000, `Fixture ${batch[i].id} produced tiny PDF: ${lenA}B`);
    assert(
      lenA === lenB && lenB === lenC,
      `Non-deterministic byte lengths for ${
        batch[i].id
      }: ${lenA}, ${lenB}, ${lenC}`,
    );
  }
});
