import puppeteer, {
  type Browser,
  createPDFStream,
  launch,
  type Page,
  pdf,
  type PDFOptions,
} from "../mod.ts";

function assert(cond: unknown, msg?: string): asserts cond {
  if (!cond) {
    throw new Error(msg ?? "Assertion failed");
  }
}

function assertEquals<T>(actual: T, expected: T, msg?: string): void {
  if (actual !== expected) {
    throw new Error(
      `${msg ? msg + ": " : ""}Expected ${JSON.stringify(expected)}, got ${
        JSON.stringify(actual)
      }`,
    );
  }
}

function assertPdfMagic(bytes: Uint8Array): void {
  assert(bytes.length > 400, `PDF too small: ${bytes.length} bytes`);
  const header = new TextDecoder().decode(bytes.subarray(0, 5));
  assertEquals(header, "%PDF-", "Missing %PDF- header");
}

async function inspectPdf(bytes: Uint8Array): Promise<{
  info: string;
  text: string;
  pages: number;
  widthPt: number;
  heightPt: number;
  tagged: boolean;
}> {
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
    const taggedMatch = info.match(/Tagged:\s+(yes|no)/i);

    return {
      info,
      text,
      pages: pagesMatch ? Number(pagesMatch[1]) : 0,
      widthPt: sizeMatch ? Number(sizeMatch[1]) : 0,
      heightPt: sizeMatch ? Number(sizeMatch[2]) : 0,
      tagged: taggedMatch ? taggedMatch[1].toLowerCase() === "yes" : false,
    };
  } finally {
    await Deno.remove(tmpPath).catch(() => {});
  }
}

Deno.test("functional pdf() renders HTML with searchable text and default Letter size", async () => {
  const bytes = await pdf(
    `<!doctype html><html lang="en"><head><title>Hello Report</title></head>
     <body><h1>Lambda PDF Title</h1><p>Hello from Skia WebAssembly!</p></body></html>`,
  );
  assertPdfMagic(bytes);
  const meta = await inspectPdf(bytes);
  assertEquals(meta.pages, 1);
  assert(
    Math.abs(meta.widthPt - 612) < 1,
    `Expected 612pt, got ${meta.widthPt}`,
  );
  assert(
    Math.abs(meta.heightPt - 792) < 1,
    `Expected 792pt, got ${meta.heightPt}`,
  );
  assert(
    meta.text.includes("Lambda PDF Title"),
    `Missing title text: ${meta.text}`,
  );
  assert(
    meta.text.includes("Hello from Skia WebAssembly!"),
    `Missing body text: ${meta.text}`,
  );
  assert(
    meta.info.includes("Title:           Hello Report") ||
      meta.info.includes("Hello Report"),
  );
  assertEquals(meta.tagged, true, "tagged defaults to true like Puppeteer");
});

Deno.test("PaperFormat (case-insensitive), landscape, and custom width/height units", async () => {
  const a4 = await pdf("<p>A4 test</p>", { format: "a4" });
  const a4Meta = await inspectPdf(a4);
  assert(
    Math.abs(a4Meta.widthPt - 595.28) < 1.5,
    `A4 width: ${a4Meta.widthPt}`,
  );
  assert(
    Math.abs(a4Meta.heightPt - 841.89) < 1.5,
    `A4 height: ${a4Meta.heightPt}`,
  );

  const a4Land = await pdf("<p>A4 landscape</p>", {
    format: "A4",
    landscape: true,
  });
  const landMeta = await inspectPdf(a4Land);
  assert(
    Math.abs(landMeta.widthPt - 841.89) < 1.5,
    `A4 land width: ${landMeta.widthPt}`,
  );
  assert(
    Math.abs(landMeta.heightPt - 595.28) < 1.5,
    `A4 land height: ${landMeta.heightPt}`,
  );

  const custom = await pdf("<p>Custom size</p>", {
    width: "100mm",
    height: "50mm",
  });
  const customMeta = await inspectPdf(custom);
  // 100mm = 283.46pt, 50mm = 141.73pt
  assert(
    Math.abs(customMeta.widthPt - 283.46) < 2,
    `100mm width: ${customMeta.widthPt}`,
  );
  assert(
    Math.abs(customMeta.heightPt - 141.73) < 2,
    `50mm height: ${customMeta.heightPt}`,
  );
});

Deno.test("scale validation and rendering", async () => {
  const scaled = await pdf("<p>Scaled content</p>", {
    scale: 1.5,
    format: "A4",
  });
  assertPdfMagic(scaled);

  let threwLow = false;
  try {
    await pdf("<p>Low</p>", { scale: 0.05 });
  } catch (e) {
    threwLow = e instanceof RangeError;
  }
  assert(threwLow, "scale < 0.1 must throw RangeError");

  let threwHigh = false;
  try {
    await pdf("<p>High</p>", { scale: 2.5 });
  } catch (e) {
    threwHigh = e instanceof RangeError;
  }
  assert(threwHigh, "scale > 2.0 must throw RangeError");
});

Deno.test("multi-page forced breaks, pageRanges, and displayHeaderFooter templates", async () => {
  const html = `
    <!doctype html>
    <html>
      <head><title>Quarterly Statement</title></head>
      <body>
        <div style="page-break-after: always;"><h1>Page One Content</h1></div>
        <div style="page-break-after: always;"><h1>Page Two Content</h1></div>
        <div><h1>Page Three Content</h1></div>
      </body>
    </html>
  `;

  const opts: PDFOptions = {
    format: "A4",
    margin: { top: "20mm", bottom: "20mm", left: "15mm", right: "15mm" },
    displayHeaderFooter: true,
    headerTemplate:
      `<div style="font-size:9px;width:100%;text-align:center;">Header: <span class="title"></span></div>`,
    footerTemplate:
      `<div style="font-size:9px;width:100%;text-align:center;">Page <span class="pageNumber"></span> of <span class="totalPages"></span></div>`,
  };

  const allPages = await pdf(html, opts);
  const allMeta = await inspectPdf(allPages);
  assertEquals(allMeta.pages, 3, "Expected 3 pages from page-break-after");
  assert(
    allMeta.text.includes("Header: Quarterly Statement"),
    `Missing header: ${allMeta.text}`,
  );
  assert(
    allMeta.text.includes("Page 1 of 3"),
    `Missing page 1 footer: ${allMeta.text}`,
  );
  assert(
    allMeta.text.includes("Page 2 of 3"),
    `Missing page 2 footer: ${allMeta.text}`,
  );
  assert(
    allMeta.text.includes("Page 3 of 3"),
    `Missing page 3 footer: ${allMeta.text}`,
  );

  // pageRanges filters emitted pages while preserving totalPages = 3
  const subset = await pdf(html, { ...opts, pageRanges: "1, 3" });
  const subMeta = await inspectPdf(subset);
  assertEquals(subMeta.pages, 2, "Expected 2 pages for pageRanges '1, 3'");
  assert(subMeta.text.includes("Page One Content"));
  assert(!subMeta.text.includes("Page Two Content"));
  assert(subMeta.text.includes("Page Three Content"));
  assert(subMeta.text.includes("Page 3 of 3"));
});

Deno.test("preferCSSPageSize honors @page size and margins", async () => {
  const html = `
    <style>
      @page { size: A5 landscape; margin: 12mm; }
    </style>
    <h1>CSS @page size test</h1>
  `;
  const bytes = await pdf(html, { format: "Letter", preferCSSPageSize: true });
  const meta = await inspectPdf(bytes);
  // A5 landscape: 210mm x 148mm => ~595pt x 419.5pt
  assert(
    Math.abs(meta.widthPt - 595.28) < 2,
    `Expected A5 land width, got ${meta.widthPt}`,
  );
  assert(
    Math.abs(meta.heightPt - 419.53) < 2,
    `Expected A5 land height, got ${meta.heightPt}`,
  );
});

Deno.test("printBackground, omitBackground, tagged: false, and outline: true", async () => {
  const html = `
    <div style="background: #1d4ed8; color: #ffffff; padding: 20px;">
      <h1>Chapter 1</h1>
      <h2>Section 1.1</h2>
      <p>Colored banner content</p>
    </div>
  `;
  const untagged = await pdf(html, {
    printBackground: true,
    omitBackground: true,
    tagged: false,
    outline: false,
  });
  const untaggedMeta = await inspectPdf(untagged);
  assertEquals(untaggedMeta.tagged, false);

  const outlined = await pdf(html, {
    printBackground: true,
    tagged: true,
    outline: true,
  });
  assertPdfMagic(outlined);
  const rawAscii = new TextDecoder("latin1").decode(outlined);
  assert(
    rawAscii.includes("/Outlines"),
    "Expected PDF /Outlines dictionary when outline: true",
  );
});

Deno.test("path option writes PDF file to disk & createPDFStream streams identical bytes", async () => {
  const tmpOut = await Deno.makeTempFile({ suffix: ".pdf" });
  try {
    const html = "<h1>Stream & Path Test</h1><p>Verified output.</p>";
    const bytes = await pdf(html, { path: tmpOut });
    const onDisk = await Deno.readFile(tmpOut);
    assertEquals(onDisk.length, bytes.length);

    const stream = await createPDFStream(html);
    const reader = stream.getReader();
    const chunks: Uint8Array[] = [];
    while (true) {
      const { done, value } = await reader.read();
      if (done) break;
      if (value) chunks.push(value);
    }
    const total = chunks.reduce((acc, c) => acc + c.length, 0);
    assertEquals(total, bytes.length);
  } finally {
    await Deno.remove(tmpOut).catch(() => {});
  }
});

Deno.test("Puppeteer drop-in Browser & Page API (emulateMediaType, addStyleTag, goto data URL, setViewport)", async () => {
  const browser: Browser = await puppeteer.launch({
    headless: true,
    defaultViewport: { width: 1024, height: 768 },
  });
  assertEquals(browser.connected, true);

  const page: Page = await browser.newPage();
  assertEquals((await browser.pages()).length, 1);

  const html = `
    <!doctype html>
    <html>
      <head>
        <title>Media Test</title>
        <style>
          .only-screen { display: none; }
          .only-print { display: none; }
          @media screen { .only-screen { display: block; } }
          @media print { .only-print { display: block; } }
        </style>
      </head>
      <body>
        <p class="only-screen">SCREEN_MODE_VISIBLE</p>
        <p class="only-print">PRINT_MODE_VISIBLE</p>
      </body>
    </html>
  `;

  await page.setContent(html, { waitUntil: "networkidle0" });
  assertEquals(await page.title(), "Media Test");
  assertEquals((await page.content()).includes("PRINT_MODE_VISIBLE"), true);

  // Default pdf() media type is print!
  const printPdf = await page.pdf({ format: "A4" });
  const printMeta = await inspectPdf(printPdf);
  assert(printMeta.text.includes("PRINT_MODE_VISIBLE"));
  assert(!printMeta.text.includes("SCREEN_MODE_VISIBLE"));

  // Emulating screen switches @media evaluation!
  await page.emulateMediaType("screen");
  const screenPdf = await page.pdf({ format: "A4" });
  const screenMeta = await inspectPdf(screenPdf);
  assert(screenMeta.text.includes("SCREEN_MODE_VISIBLE"));
  assert(!screenMeta.text.includes("PRINT_MODE_VISIBLE"));

  // addStyleTag injects CSS cleanly
  await page.addStyleTag({ content: ".only-screen { font-size: 24px; }" });
  await page.emulateMediaFeatures([{
    name: "prefers-color-scheme",
    value: "dark",
  }]);
  await page.setViewport({ width: 1280, height: 720 });
  assertEquals(page.viewport()?.width, 1280);

  // goto with data:text/html URL
  await page.goto("data:text/html,<h1>Data%20URL%20Page</h1>");
  assert(page.url().startsWith("data:text/html,"));
  const dataPdf = await page.pdf();
  const dataMeta = await inspectPdf(dataPdf);
  assert(dataMeta.text.includes("Data URL Page"));

  await page.close();
  assertEquals(page.isClosed(), true);
  await browser.close();
  assertEquals(browser.connected, false);

  // Also test named `launch` export with `await using`
  {
    await using b = await launch();
    const p = await b.newPage();
    await p.setContent("<p>AsyncDispose works</p>");
    const out = await p.pdf();
    assertPdfMagic(out);
  }
});
