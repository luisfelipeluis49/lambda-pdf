import { pdf } from "../mod.ts";

function assert(cond: unknown, msg?: string): asserts cond {
  if (!cond) throw new Error(msg ?? "Assertion failed");
}

async function runTool(
  cmd: string,
  args: string[],
): Promise<{ code: number; stdout: string; stderr: string }> {
  const out = await new Deno.Command(cmd, { args }).output();
  return {
    code: out.code,
    stdout: new TextDecoder().decode(out.stdout),
    stderr: new TextDecoder().decode(out.stderr),
  };
}

async function withTempPdf<T>(
  bytes: Uint8Array,
  fn: (path: string) => Promise<T>,
): Promise<T> {
  const tmpPath = await Deno.makeTempFile({ suffix: ".pdf" });
  try {
    await Deno.writeFile(tmpPath, bytes);
    return await fn(tmpPath);
  } finally {
    await Deno.remove(tmpPath).catch(() => {});
  }
}

Deno.test("v0.8.6: PDF/A-3b embeds Factur-X/ZUGFeRD XML attachment and rejects encryption", async () => {
  const facturX =
    `<?xml version="1.0" encoding="UTF-8"?>\n<rsm:CrossIndustryInvoice xmlns:rsm="urn:un:unece:uncefact:data:standard:CrossIndustryInvoice:100"><rsm:ExchangedDocument><ram:ID xmlns:ram="urn:un:unece:uncefact:data:standard:ReusableAggregateBusinessInformationEntity:100">INV-2026-001</ram:ID></rsm:ExchangedDocument></rsm:CrossIndustryInvoice>`;

  const bytes = await pdf(
    `<html lang="en"><head><title>Invoice INV-2026-001</title></head><body><h1>Invoice INV-2026-001</h1><p>Total: EUR 1,250.00</p></body></html>`,
    {
      format: "A4",
      metadata: {
        title: "Invoice INV-2026-001",
        author: "Acme Billing",
        pdfa: "3b",
      },
      attachments: [
        {
          name: "factur-x.xml",
          data: facturX,
          mimeType: "text/xml",
          description: "Factur-X / ZUGFeRD XML Invoice",
          relationship: "Alternative",
        },
      ],
    },
  );

  const raw = new TextDecoder("latin1").decode(bytes);
  assert(raw.includes("<pdfaid:part>3</pdfaid:part>"), "missing PDF/A-3 part");
  assert(
    raw.includes("pdfaExtension:schemas"),
    "missing PDF/A-3 extension schema",
  );
  assert(raw.includes("fx:DocumentFileName"), "missing Factur-X schema");
  assert(raw.includes("/EmbeddedFiles"), "missing /EmbeddedFiles name tree");
  assert(raw.includes("/AF ["), "missing /AF catalog array");
  assert(
    raw.includes("/AFRelationship /Alternative"),
    "missing /AFRelationship",
  );
  assert(
    raw.includes("/Subtype /text#2Fxml"),
    "missing escaped /Subtype /text#2Fxml",
  );
  assert(raw.includes("(factur-x.xml)"), "missing factur-x.xml filespec");

  await withTempPdf(bytes, async (path) => {
    const info = await runTool("pdfinfo", [path]);
    assert(info.code === 0, `pdfinfo failed: ${info.stderr}`);
    assert(/Pages:\s+1\b/.test(info.stdout), info.stdout);
  });

  // PDF/A forbids encryption -> must throw RangeError
  let threwRangeError = false;
  try {
    await pdf("<p>Conflict</p>", {
      metadata: { pdfa: "3b" },
      encryption: { userPassword: "secret" },
    });
  } catch (err) {
    threwRangeError = err instanceof RangeError;
  }
  assert(
    threwRangeError,
    "Expected RangeError when combining pdfa + encryption",
  );
});

Deno.test("v0.8.6: PDF/UA-1 emits XMP pdfuaid, DisplayDocTitle, Tabs /S, Lbl/LBody, ColSpan/RowSpan, BBox, Lang, and artifacts", async () => {
  const bytes = await pdf(
    `<html lang="en"><body>
      <h1>Accessible Report</h1>
      <p lang="fr">Bonjour le monde</p>
      <ul><li>First item</li><li>Second item</li></ul>
      <table>
        <tr><th colspan="2">Summary</th></tr>
        <tr><td rowspan="2">A</td><td>B</td></tr>
        <tr><td>C</td></tr>
      </table>
      <svg width="48" height="48" viewBox="0 0 48 48"><title>Chart Logo</title><rect width="48" height="48" fill="#1d4ed8"/></svg>
      <img alt="" src="data:image/svg+xml,<svg xmlns='http://www.w3.org/2000/svg' width='12' height='12'><rect width='12' height='12'/></svg>"/>
      <hr/>
    </body></html>`,
    {
      format: "A4",
      metadata: { pdfua: true },
    },
  );

  const raw = new TextDecoder("latin1").decode(bytes);
  assert(
    raw.includes("<pdfuaid:part>1</pdfuaid:part>"),
    "missing pdfuaid:part",
  );
  assert(
    raw.includes("<dc:title>"),
    "expected guaranteed non-empty dc:title in PDF/UA XMP",
  );
  assert(
    raw.includes("/DisplayDocTitle true"),
    "missing /DisplayDocTitle true",
  );
  assert(raw.includes("/Tabs /S"), "missing /Tabs /S on Page");
  assert(raw.includes("/S /Lbl"), "missing /S /Lbl for list marker");
  assert(raw.includes("/S /LBody"), "missing /S /LBody for list body");
  assert(raw.includes("/ColSpan 2"), "missing /ColSpan 2");
  assert(raw.includes("/RowSpan 2"), "missing /RowSpan 2");
  assert(raw.includes("/BBox ["), "missing Figure /BBox");
  assert(raw.includes("/Lang (fr)"), "missing per-element /Lang (fr)");
  assert(
    raw.includes("/Alt (Chart Logo)"),
    "missing SVG <title> /Alt fallback",
  );

  // Only 1 /S /Figure (the SVG with <title>), NOT the decorative alt="" <img>
  const figureMatches = raw.match(/\/S \/Figure\b/g) ?? [];
  assert(
    figureMatches.length === 1,
    `Expected exactly 1 Figure (decorative img must be artifact), found ${figureMatches.length}`,
  );
});

Deno.test("v0.8.6: AES-256 R=6 encryption protects PDF and decrypts cleanly with Poppler -upw/-opw", async () => {
  const secretPhrase = "CONFIDENTIAL REPORT 2026";
  const bytes = await pdf(
    `<html><head><title>Secret Doc</title></head><body><h1>${secretPhrase}</h1><p>Protected body content.</p></body></html>`,
    {
      format: "A4",
      encryption: {
        userPassword: "user-pass-2026",
        ownerPassword: "owner-secret-2026",
        permissions: {
          printing: "highResolution",
          modifying: false,
          copying: true,
          annotating: false,
        },
      },
    },
  );

  const raw = new TextDecoder("latin1").decode(bytes);
  assert(raw.startsWith("%PDF-2.0"), "expected PDF 2.0 header for AES-256 R=6");
  assert(raw.includes("/Encrypt "), "missing /Encrypt entry");
  assert(raw.includes("/V 5"), "missing /V 5");
  assert(raw.includes("/R 6"), "missing /R 6");
  assert(raw.includes("/CFM /AESV3"), "missing /CFM /AESV3");
  assert(
    !raw.includes(secretPhrase),
    "plaintext secret must not appear unencrypted in PDF bytes",
  );

  await withTempPdf(bytes, async (path) => {
    // Without password -> must fail!
    const noPw = await runTool("pdfinfo", [path]);
    assert(
      noPw.code !== 0,
      `Expected pdfinfo without password to fail, got stdout:\n${noPw.stdout}`,
    );

    // With user password -> must succeed!
    const withUserPw = await runTool("pdfinfo", [
      "-upw",
      "user-pass-2026",
      path,
    ]);
    assert(
      withUserPw.code === 0,
      `pdfinfo -upw failed: ${withUserPw.stderr}`,
    );
    assert(
      /Encrypted:\s+yes\b.*algorithm:AES-256/.test(withUserPw.stdout),
      `Expected Encrypted: yes (AES-256), got:\n${withUserPw.stdout}`,
    );
    assert(
      withUserPw.stdout.includes(
        "print:yes copy:yes change:no addNotes:no",
      ),
      `Expected exact permission flags, got:\n${withUserPw.stdout}`,
    );

    // With owner password -> must succeed!
    const withOwnerPw = await runTool("pdfinfo", [
      "-opw",
      "owner-secret-2026",
      path,
    ]);
    assert(
      withOwnerPw.code === 0,
      `pdfinfo -opw failed: ${withOwnerPw.stderr}`,
    );

    // Extract text with user password -> must recover exact text!
    const extracted = await runTool("pdftotext", [
      "-upw",
      "user-pass-2026",
      path,
      "-",
    ]);
    assert(
      extracted.code === 0,
      `pdftotext -upw failed: ${extracted.stderr}`,
    );
    assert(
      extracted.stdout.includes(secretPhrase),
      `Expected decrypted text to contain "${secretPhrase}", got:\n${extracted.stdout}`,
    );
  });
});

Deno.test("v0.8.6: PAdES sign() callback receives exact 32-byte ByteRange SHA-256 and embeds signature", async () => {
  let receivedDigest: Uint8Array | null = null;
  const mockCms = new Uint8Array([
    0x30,
    0x82,
    0x00,
    0x10,
    0xDE,
    0xAD,
    0xBE,
    0xEF,
    0xCA,
    0xFE,
    0xBA,
    0xBE,
    0x01,
    0x02,
    0x03,
    0x04,
  ]);

  const bytes = await pdf(
    "<html><body><h1>Signed Agreement</h1><p>Executed electronically.</p></body></html>",
    {
      format: "A4",
      sign: (digestSha256) => {
        receivedDigest = new Uint8Array(digestSha256);
        return Promise.resolve(mockCms);
      },
    },
  );

  assert(receivedDigest !== null, "sign() callback was never invoked");
  assert(
    (receivedDigest as Uint8Array).byteLength === 32,
    `Expected 32-byte SHA-256 digest, got ${
      (receivedDigest as Uint8Array).byteLength
    }`,
  );

  const raw = new TextDecoder("latin1").decode(bytes);
  assert(raw.includes("/Type /Sig"), "missing /Type /Sig");
  assert(
    raw.includes("/SubFilter /ETSI.CAdES.detached"),
    "missing /SubFilter /ETSI.CAdES.detached",
  );
  assert(raw.includes("/AcroForm"), "missing /AcroForm");

  const brMatch = /\/ByteRange\s*\[\s*(\d+)\s+(\d+)\s+(\d+)\s+(\d+)\s*\]/.exec(
    raw,
  );
  assert(brMatch !== null, "missing /ByteRange");
  const a = Number(brMatch[2]);
  const b = Number(brMatch[3]);
  const c = Number(brMatch[4]);
  assert(b + c === bytes.byteLength, "ByteRange does not reach exact EOF");

  // Verify embedded uppercase hex signature at `/Contents <...>`
  const embeddedHexPrefix = new TextDecoder("latin1").decode(
    bytes.subarray(a + 1, a + 1 + mockCms.length * 2),
  );
  assert(
    embeddedHexPrefix === "30820010DEADBEEFCAFEBABE01020304",
    `Unexpected /Contents hex prefix: ${embeddedHexPrefix}`,
  );

  // Independently verify SHA-256 over the exact ByteRange slices matches receivedDigest!
  const verifyBuf = new Uint8Array(a + c);
  verifyBuf.set(bytes.subarray(0, a), 0);
  verifyBuf.set(bytes.subarray(b, b + c), a);
  const recomputed = new Uint8Array(
    await crypto.subtle.digest("SHA-256", verifyBuf),
  );
  for (let i = 0; i < 32; i++) {
    assert(
      recomputed[i] === (receivedDigest as Uint8Array)[i],
      `ByteRange SHA-256 mismatch at byte ${i}`,
    );
  }

  await withTempPdf(bytes, async (path) => {
    const info = await runTool("pdfinfo", [path]);
    assert(info.code === 0, `pdfinfo failed on signed PDF: ${info.stderr}`);
  });
});

Deno.test("v0.8.6: True /Subtype /Form XObjects deduplicate multi-page headers/fixed overlays and CSS @page margin boxes render counters", async () => {
  // 1. Multi-page static header + position:fixed watermark -> genuine /Subtype /Form XObject
  const paragraphs = Array.from(
    { length: 40 },
    (_, i) => `<p style="margin:18px 0;">Paragraph item ${i + 1}</p>`,
  ).join("\n");

  const formBytes = await pdf(
    `<html><body>
      <div style="position:fixed;top:0;right:0;font-size:10px;">DRAFT-WATERMARK</div>
      ${paragraphs}
    </body></html>`,
    {
      format: "A4",
      margin: { top: "54px", bottom: "48px", left: "36px", right: "36px" },
      displayHeaderFooter: true,
      headerTemplate:
        `<div style="font-size:9px;padding:4px 16px;">SHARED CORP HEADER</div>`,
      footerTemplate:
        `<div style="font-size:9px;padding:4px 16px;">Page <span class="pageNumber"></span> / <span class="totalPages"></span></div>`,
    },
  );

  const formRaw = new TextDecoder("latin1").decode(formBytes);
  assert(
    formRaw.includes("/Subtype /Form"),
    "expected genuine /Subtype /Form XObject in multi-page PDF",
  );
  assert(formRaw.includes("/Fm0 "), "expected /Fm0 Form XObject reference");

  await withTempPdf(formBytes, async (path) => {
    const text = await runTool("pdftotext", [path, "-"]);
    assert(text.code === 0, `pdftotext failed: ${text.stderr}`);
    const hdrCount = (text.stdout.match(/SHARED CORP HEADER/g) ?? []).length;
    const wmCount = (text.stdout.match(/DRAFT-WATERMARK/g) ?? []).length;
    assert(
      hdrCount >= 2,
      `Expected SHARED CORP HEADER on every page (>=2), found ${hdrCount}:\n${text.stdout}`,
    );
    assert(
      wmCount >= 2,
      `Expected DRAFT-WATERMARK on every page (>=2), found ${wmCount}:\n${text.stdout}`,
    );
  });

  // 2. CSS @page margin boxes with counter(page) / counter(pages) (displayHeaderFooter = false!)
  const marginBoxBytes = await pdf(
    `<html>
      <head>
        <style>
          @page {
            size: A4;
            margin: 22mm 15mm;
            @top-left { content: "Confidential"; font-size: 9pt; color: #444; }
            @bottom-right { content: "Page " counter(page) " / " counter(pages); font-size: 9pt; }
          }
          .page { break-after: page; }
        </style>
      </head>
      <body>
        <div class="page"><h1>Chapter One</h1><p>First page content.</p></div>
        <div><h1>Chapter Two</h1><p>Second page content.</p></div>
      </body>
    </html>`,
    {
      preferCSSPageSize: true,
      displayHeaderFooter: false,
    },
  );

  await withTempPdf(marginBoxBytes, async (path) => {
    const text = await runTool("pdftotext", [path, "-"]);
    assert(text.code === 0, `pdftotext failed: ${text.stderr}`);
    const confCount = (text.stdout.match(/Confidential/g) ?? []).length;
    assert(
      confCount === 2,
      `Expected @top-left "Confidential" on both pages, found ${confCount}:\n${text.stdout}`,
    );
    assert(
      text.stdout.includes("Page 1 / 2") && text.stdout.includes("Page 2 / 2"),
      `Expected @bottom-right counters "Page 1 / 2" and "Page 2 / 2", got:\n${text.stdout}`,
    );
  });
});
