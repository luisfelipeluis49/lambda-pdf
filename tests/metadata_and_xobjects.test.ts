import {
  hasNativeRenderer,
  type NativePdfRenderer,
  pdf,
  type PDFMetadata,
  registerNativeRenderer,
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
  pageTexts: string[];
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
    const pages = pagesMatch ? Number(pagesMatch[1]) : 0;

    const pageTexts: string[] = [];
    for (let p = 1; p <= pages; p++) {
      const pageRes = await new Deno.Command("pdftotext", {
        args: ["-f", String(p), "-l", String(p), tmpPath, "-"],
      }).output();
      pageTexts.push(new TextDecoder().decode(pageRes.stdout));
    }

    return { info, text, pages, pageTexts };
  } finally {
    await Deno.remove(tmpPath).catch(() => {});
  }
}

Deno.test("v0.8.0: extended PDF metadata populates Title, Author, Subject, Keywords, and Creator", async () => {
  const metadata: PDFMetadata = {
    title: "Annual Architecture Review",
    author: "Ada Lovelace",
    subject: "Serverless PDF Engine Design",
    keywords: "pdf, skia, wasm, serverless",
    creator: "Custom Report Generator 2.0",
  };

  const bytes = await pdf(
    `<!doctype html><html><head><title>Ignored HTML Title</title></head>
     <body><h1>Metadata Test</h1><p>Verifying Info dictionary fields.</p></body></html>`,
    { metadata },
  );
  assertPdfMagic(bytes);

  const { info, pages } = await inspectPdf(bytes);
  assertEquals(pages, 1);
  assert(
    info.includes("Annual Architecture Review"),
    `Missing custom Title in pdfinfo:\n${info}`,
  );
  assert(
    info.includes("Ada Lovelace"),
    `Missing Author in pdfinfo:\n${info}`,
  );
  assert(
    info.includes("Serverless PDF Engine Design"),
    `Missing Subject in pdfinfo:\n${info}`,
  );
  assert(
    info.includes("pdf, skia, wasm, serverless"),
    `Missing Keywords in pdfinfo:\n${info}`,
  );
  assert(
    info.includes("Custom Report Generator 2.0"),
    `Missing Creator in pdfinfo:\n${info}`,
  );

  // Default creator and HTML <title> fallback when metadata is omitted.
  const defaultBytes = await pdf(
    `<!doctype html><html><head><title>Fallback Document Title</title></head>
     <body><p>Default metadata check.</p></body></html>`,
  );
  assertPdfMagic(defaultBytes);
  const defaultMeta = await inspectPdf(defaultBytes);
  assert(
    defaultMeta.info.includes("Fallback Document Title"),
    `Missing HTML <title> fallback:\n${defaultMeta.info}`,
  );
  assert(
    defaultMeta.info.includes("@pdfs/lambda-pdf"),
    `Missing default Creator "@pdfs/lambda-pdf":\n${defaultMeta.info}`,
  );
});

Deno.test("v0.8.0: metadata.pdfa emits valid PDF with XMP PDF/A-2b metadata", async () => {
  const bytes = await pdf(
    `<!doctype html><html lang="en"><head><title>Archival Statement</title></head>
     <body><h1>Archival Invoice #9001</h1><p>PDF/A-2b compliant archival document.</p></body></html>`,
    {
      metadata: {
        title: "Archival Invoice #9001",
        author: "Lambda PDF Archive",
        pdfa: true,
      },
    },
  );
  assertPdfMagic(bytes);

  const raw = new TextDecoder("latin1").decode(bytes);
  assert(
    raw.includes("pdfaid:part"),
    "Expected XMP pdfaid:part entry in PDF/A output",
  );
  assert(
    raw.includes("OutputIntents"),
    "Expected sRGB OutputIntents in PDF/A output",
  );

  const { pages, text } = await inspectPdf(bytes);
  assertEquals(pages, 1);
  assert(text.includes("Archival Invoice #9001"));
});

Deno.test("v0.8.0: multi-page Picture reuse repeats thead, position: fixed, and static header across all pages", async () => {
  const rows = Array.from(
    { length: 45 },
    (_, i) =>
      `<tr><td>SKU-${String(i + 1).padStart(3, "0")}</td><td>Widget line item ${
        i + 1
      }</td><td>$${(i + 1) * 10}.00</td></tr>`,
  ).join("\n");

  const html = `<!doctype html>
  <html>
    <head>
      <style>
        body { font-family: sans-serif; font-size: 12px; margin: 0; }
        .watermark {
          position: fixed;
          top: 8px;
          right: 12px;
          padding: 4px 8px;
          background: #fef3c7;
          color: #92400e;
          font-size: 10px;
          font-weight: bold;
        }
        table { width: 100%; border-collapse: collapse; margin-top: 28px; }
        th { background: #1e293b; color: #ffffff; text-align: left; padding: 8px; }
        td { border-bottom: 1px solid #cbd5e1; padding: 8px; }
      </style>
    </head>
    <body>
      <div class="watermark">FIXED-WATERMARK-TAG</div>
      <table>
        <thead>
          <tr>
            <th>COL-SKU</th>
            <th>COL-DESCRIPTION</th>
            <th>COL-TOTAL</th>
          </tr>
        </thead>
        <tbody>${rows}</tbody>
      </table>
    </body>
  </html>`;

  const bytes = await pdf(html, {
    format: "A4",
    printBackground: true,
    margin: { top: "48px", bottom: "48px", left: "28px", right: "28px" },
    displayHeaderFooter: true,
    headerTemplate:
      `<div style="font-size:9px;width:100%;padding:4px 24px;color:#334155;">STATIC-MARGIN-HEADER</div>`,
    footerTemplate:
      `<div style="font-size:9px;width:100%;padding:4px 24px;color:#334155;">Page <span class="pageNumber"></span> of <span class="totalPages"></span></div>`,
  });
  assertPdfMagic(bytes);

  const { pages, pageTexts } = await inspectPdf(bytes);
  assert(pages >= 2, `Expected >= 2 pages, got ${pages}`);

  for (let i = 0; i < pages; i++) {
    const pText = pageTexts[i];
    assert(
      pText.includes("COL-SKU") && pText.includes("COL-DESCRIPTION"),
      `Page ${i + 1} missing repeated <thead> header:\n${pText}`,
    );
    assert(
      pText.includes("FIXED-WATERMARK-TAG"),
      `Page ${i + 1} missing position: fixed watermark:\n${pText}`,
    );
    assert(
      pText.includes("STATIC-MARGIN-HEADER"),
      `Page ${i + 1} missing static header template:\n${pText}`,
    );
    assert(
      pText.includes(`Page ${i + 1} of ${pages}`),
      `Page ${i + 1} missing dynamic page number footer:\n${pText}`,
    );
  }
});

Deno.test("v0.8.0: registerNativeRenderer / hasNativeRenderer intercepts pdf(), falls back on load error, and resets cleanly", async () => {
  assertEquals(hasNativeRenderer(), false);

  const syntheticPdf = new TextEncoder().encode(
    "%PDF-1.7\n%native-mock\n%%EOF",
  );
  let capturedJson = "";

  const mockNative: NativePdfRenderer = (requestJson: string): Uint8Array => {
    capturedJson = requestJson;
    return syntheticPdf;
  };

  try {
    registerNativeRenderer(mockNative);
    assertEquals(hasNativeRenderer(), true);

    const intercepted = await pdf("<h1>Native Intercept</h1>", {
      metadata: { title: "Native Hook Title", author: "Native Tester" },
    });
    assertEquals(
      new TextDecoder().decode(intercepted),
      "%PDF-1.7\n%native-mock\n%%EOF",
    );
    const parsed = JSON.parse(capturedJson) as {
      html: string;
      metadata?: PDFMetadata;
    };
    assertEquals(parsed.html, "<h1>Native Intercept</h1>");
    assertEquals(parsed.metadata?.title, "Native Hook Title");
    assertEquals(parsed.metadata?.author, "Native Tester");

    // Simulate a native addon load/dlopen failure -> should seamlessly fall back to Wasm.
    registerNativeRenderer(() => {
      const err = new Error("Failed to load native addon") as Error & {
        code?: string;
      };
      err.code = "ERR_DLOPEN_FAILED";
      throw err;
    });
    const fallbackBytes = await pdf("<h1>Fallback To Wasm</h1>");
    assertPdfMagic(fallbackBytes);
    const fallbackMeta = await inspectPdf(fallbackBytes);
    assert(
      fallbackMeta.text.includes("Fallback To Wasm"),
      "Expected Wasm fallback output to contain rendered HTML text",
    );
  } finally {
    registerNativeRenderer(null);
  }

  assertEquals(hasNativeRenderer(), false);

  // Confirm normal Wasm rendering works after unregistering.
  const wasmBytes = await pdf("<h1>Back On Wasm</h1>");
  assertPdfMagic(wasmBytes);
  const wasmMeta = await inspectPdf(wasmBytes);
  assert(wasmMeta.text.includes("Back On Wasm"));
});
