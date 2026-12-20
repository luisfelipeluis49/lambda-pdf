import { deflateSync } from "node:zlib";
import { pdf } from "../mod.ts";
import { bytesToBase64 } from "../src/io.ts";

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

function findPageWordYMin(
  bboxXml: string,
  pageIndexZeroBased: number,
  word: string,
): number | null {
  const pages = [...bboxXml.matchAll(/<page\b[^>]*>([\s\S]*?)<\/page>/g)];
  const pageHtml = pages[pageIndexZeroBased]?.[1];
  if (!pageHtml) return null;
  const re = new RegExp(
    `<word xMin="[0-9.]+" yMin="([0-9.]+)"[^>]*>${
      word.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")
    }</word>`,
  );
  const m = pageHtml.match(re);
  return m ? Number(m[1]) : null;
}

// CRC32 + minimal PNG encoder to generate a realistic photo-like 600x400 RGB PNG
// for testing `imageQuality` + `maxImageDpi` compression without external fixtures.
const CRC_TABLE = (() => {
  const t = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) {
      c = (c & 1) ? (0xedb88320 ^ (c >>> 1)) : (c >>> 1);
    }
    t[n] = c >>> 0;
  }
  return t;
})();

function crc32(bytes: Uint8Array): number {
  let c = 0xffffffff;
  for (let i = 0; i < bytes.length; i++) {
    c = CRC_TABLE[(c ^ bytes[i]) & 0xff] ^ (c >>> 8);
  }
  return (c ^ 0xffffffff) >>> 0;
}

function pngChunk(type: string, data: Uint8Array): Uint8Array {
  const out = new Uint8Array(12 + data.length);
  const dv = new DataView(out.buffer);
  dv.setUint32(0, data.length, false);
  for (let i = 0; i < 4; i++) out[4 + i] = type.charCodeAt(i);
  out.set(data, 8);
  dv.setUint32(8 + data.length, crc32(out.subarray(4, 8 + data.length)), false);
  return out;
}

function makeSyntheticPhotoPng(width: number, height: number): Uint8Array {
  const stride = 1 + width * 3;
  const raw = new Uint8Array(stride * height);
  let seed = 0x12345678;
  for (let y = 0; y < height; y++) {
    const rowOff = y * stride;
    raw[rowOff] = 0; // filter None
    for (let x = 0; x < width; x++) {
      // Smooth gradient + fine pseudo-noise so lossless Flate stays large while JPEG shrinks dramatically.
      seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
      const noise = ((seed >>> 24) & 0x3f) - 32;
      const r = Math.max(
        0,
        Math.min(255, Math.round((x * 255) / width) + noise),
      );
      const g = Math.max(
        0,
        Math.min(255, Math.round((y * 255) / height) + (noise >> 1)),
      );
      const b = Math.max(
        0,
        Math.min(
          255,
          Math.round(((x + y) * 128) / (width + height)) - (noise >> 1),
        ),
      );
      const p = rowOff + 1 + x * 3;
      raw[p] = r;
      raw[p + 1] = g;
      raw[p + 2] = b;
    }
  }
  const ihdr = new Uint8Array(13);
  const idv = new DataView(ihdr.buffer);
  idv.setUint32(0, width, false);
  idv.setUint32(4, height, false);
  ihdr[8] = 8; // bit depth
  ihdr[9] = 2; // RGB
  const idat = new Uint8Array(deflateSync(raw));
  const sig = new Uint8Array([137, 80, 78, 71, 13, 10, 26, 10]);
  const c1 = pngChunk("IHDR", ihdr);
  const c2 = pngChunk("IDAT", idat);
  const c3 = pngChunk("IEND", new Uint8Array(0));
  const png = new Uint8Array(sig.length + c1.length + c2.length + c3.length);
  let off = 0;
  for (const part of [sig, c1, c2, c3]) {
    png.set(part, off);
    off += part.length;
  }
  return png;
}

Deno.test("v0.8.5: HTML form controls, <select> selected-only, <progress>/<meter>, <details>, [hidden]", async () => {
  const html = `
    <div style="font-family: sans-serif; padding: 16px;">
      <p><input type="checkbox" checked> AgreedToTerms <input type="radio" checked> PlanPro</p>
      <p><input type="text" value="AliceInput"> <input type="email" placeholder="alice@example.com"></p>
      <p>
        <select>
          <option>UnselectedFirstOption</option>
          <option selected>ChosenOptionOnly</option>
          <option>UnselectedThirdOption</option>
        </select>
      </p>
      <p><textarea rows="2">NoteLineOne</textarea> <button>SaveForm</button></p>
      <p><progress value="0.7" max="1"></progress> <meter value="0.6" min="0" max="1"></meter></p>
      <details>
        <summary>VisibleSummary</summary>
        <p>CollapsedSecretParagraph</p>
        CollapsedSecretText
      </details>
      <div hidden>CompletelyHiddenBlock</div>
    </div>
  `;
  const bytes = await pdf(html, { printBackground: true });
  const meta = await inspectPdf(bytes);
  assert(meta.pages === 1, `expected 1 page, got ${meta.pages}`);
  assert(meta.fullText.includes("AgreedToTerms"), "missing checkbox label");
  assert(meta.fullText.includes("AliceInput"), "missing text input value");
  assert(meta.fullText.includes("ChosenOptionOnly"), "missing selected option");
  assert(
    !meta.fullText.includes("UnselectedFirstOption"),
    "select must not dump unselected options",
  );
  assert(
    !meta.fullText.includes("UnselectedThirdOption"),
    "select must not dump unselected options",
  );
  assert(meta.fullText.includes("NoteLineOne"), "missing textarea text");
  assert(meta.fullText.includes("SaveForm"), "missing button label");
  assert(meta.fullText.includes("VisibleSummary"), "missing details summary");
  assert(
    !meta.fullText.includes("CollapsedSecretParagraph"),
    "closed details must hide child elements",
  );
  assert(
    !meta.fullText.includes("CollapsedSecretText"),
    "closed details must hide raw text",
  );
  assert(
    !meta.fullText.includes("CompletelyHiddenBlock"),
    "[hidden] element must not render",
  );
});

Deno.test("v0.8.5: tables with <colgroup>, <caption>, border-collapse, <td style='display:flex'>, and <thead>/<tfoot>", async () => {
  const rows = Array.from(
    { length: 30 },
    (_, i) =>
      `<tr>
        <td style="border: 1px solid #444; display: flex; justify-content: space-between;"><span>Item${
        i + 1
      }</span><span>Tag</span></td>
        <td style="border: 1px solid #444;">Qty ${i + 1}</td>
        <td style="border: 1px solid #444;">$${(i + 1) * 10}</td>
      </tr>`,
  ).join("");
  const html = `
    <style>
      body { margin: 20px; font-family: sans-serif; font-size: 11px; }
      table { width: 100%; border-collapse: collapse; table-layout: fixed; }
      thead { background: #1e3a8a; color: #ffffff; }
      tfoot { background: #f1f5f9; font-weight: bold; }
      th, td { padding: 6px; }
    </style>
    <table>
      <caption>QuarterlyInvoiceCaption</caption>
      <colgroup><col style="width: 50%;"><col span="2"></colgroup>
      <thead><tr><th style="border:1px solid #444;">Description</th><th style="border:1px solid #444;">Count</th><th style="border:1px solid #444;">Total</th></tr></thead>
      <tbody>${rows}</tbody>
      <tfoot><tr><td colspan="2" style="border:1px solid #444;">FooterGrandTotal</td><td style="border:1px solid #444;">$4650</td></tr></tfoot>
    </table>
  `;
  const bytes = await pdf(html, {
    width: "600px",
    height: "420px",
    printBackground: true,
  });
  const meta = await inspectPdf(bytes);
  assert(meta.pages >= 2, `expected multi-page table, got ${meta.pages}`);
  assert(
    meta.fullText.includes("QuarterlyInvoiceCaption"),
    "missing table caption",
  );
  assert(meta.fullText.includes("Item1"), "missing flex cell content");
  assert(meta.fullText.includes("Tag"), "missing second flex child in td");
  // Repeatable tfoot should appear on more than one page!
  const footerOccurrences =
    (meta.fullText.match(/FooterGrandTotal/g) ?? []).length;
  assert(
    footerOccurrences >= 2,
    `expected repeatable tfoot on split table pages, saw ${footerOccurrences}`,
  );
});

Deno.test("v0.8.5: @page :first margin isolation, text-overflow: ellipsis, BorderStyle::Double, box-shadow inset, and HTML5 entities", async () => {
  const html = `
    <style>
      @page { margin: 24px; }
      @page :first { margin-top: 140px; }
      body { margin: 0; font-family: sans-serif; font-size: 13px; }
      .ellip { width: 110px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
      .dbl { border: 6px double #1d4ed8; box-shadow: inset 0 2px 6px rgba(0,0,0,0.35); padding: 8px; }
      .p2 { break-before: always; }
    </style>
    <p>PageOneMarker</p>
    <div class="ellip">SuperLongEllipsisCandidateThatMustTruncateCleanly</div>
    <div class="dbl">Caf&eacute; Espa&ntilde;a &uuml;ber &le; &ge; &ne; x&sup2; &micro;m</div>
    <hr style="border: none; border-top: 2px dashed #dc2626;" />
    <p class="p2">PageTwoMarker</p>
  `;
  const bytes = await pdf(html, {
    width: "500px",
    height: "400px",
    preferCSSPageSize: true,
    printBackground: true,
  });
  const meta = await inspectPdf(bytes);
  assert(meta.pages === 2, `expected 2 pages, got ${meta.pages}`);

  const y1 = findPageWordYMin(meta.bboxXml, 0, "PageOneMarker");
  const y2 = findPageWordYMin(meta.bboxXml, 1, "PageTwoMarker");
  assert(
    y1 !== null && y2 !== null,
    `missing page markers in bbox XML: y1=${y1}, y2=${y2}`,
  );
  // Page 1 has margin-top: 140px (~105pt) vs Page 2 margin-top: 24px (~18pt)!
  assert(
    y1 > y2 + 50,
    `expected Page 1 (@page :first) yMin (${y1}) >> Page 2 yMin (${y2})`,
  );

  // Ellipsis truncation must emit horizontal ellipsis and omit tail of overflowing text.
  assert(
    meta.fullText.includes("\u2026"),
    `expected ellipsis U+2026 in text: ${meta.fullText}`,
  );
  assert(
    !meta.fullText.includes("MustTruncateCleanly"),
    "overflowing suffix should be truncated by text-overflow: ellipsis",
  );

  // Extended HTML5 named entities decoded.
  assert(
    meta.fullText.includes("Caf\u00e9") &&
      meta.fullText.includes("Espa\u00f1a") &&
      meta.fullText.includes("\u00fcber"),
    `expected decoded Latin entities in text: ${meta.fullText}`,
  );
});

Deno.test("v0.8.5: SVG <defs>, <use>, <symbol>, <clipPath>, <marker>, and embedded <style>", async () => {
  const html = `
    <div style="padding: 16px;">
      <svg xmlns="http://www.w3.org/2000/svg" width="240" height="120" viewBox="0 0 240 120">
        <style>
          .st0 { fill: #c2461f; }
          #diagram .accent { stroke: #1d4ed8; stroke-width: 2; }
        </style>
        <defs>
          <symbol id="dot" viewBox="0 0 20 20">
            <circle cx="10" cy="10" r="8" class="st0" />
          </symbol>
          <clipPath id="clipBox">
            <rect x="0" y="0" width="80" height="50" />
          </clipPath>
          <marker id="arr" viewBox="0 0 10 10" refX="5" refY="5" markerWidth="6" markerHeight="6" orient="auto">
            <path d="M 0 0 L 10 5 L 0 10 z" fill="#1d4ed8" />
          </marker>
        </defs>
        <g id="diagram">
          <rect x="0" y="0" width="120" height="80" class="st0" clip-path="url(#clipBox)" />
          <use href="#dot" x="100" y="10" width="24" height="24" />
          <line x1="20" y1="90" x2="200" y2="90" class="accent" marker-end="url(#arr)" />
          <text x="140" y="30" font-size="14" class="st0">VectorBadge</text>
        </g>
      </svg>
    </div>
  `;
  const bytes = await pdf(html, { printBackground: true });
  const meta = await inspectPdf(bytes);
  assert(meta.pages === 1);
  assert(meta.fullText.includes("VectorBadge"), "missing SVG label text");
  assert(bytes.byteLength > 1500, "expected substantial vector PDF output");
});

Deno.test("v0.8.5: imageQuality + maxImageDpi shrinks embedded photo PDF significantly", async () => {
  const pngBytes = makeSyntheticPhotoPng(600, 400);
  const pngB64 = bytesToBase64(pngBytes);
  const html = `
    <div style="padding: 16px;">
      <p>Photo compression test</p>
      <img src="data:image/png;base64,${pngB64}" style="width: 200px; height: 133px;" />
    </div>
  `;

  const losslessPdf = await pdf(html, { printBackground: true });
  const compressedPdf = await pdf(html, {
    printBackground: true,
    imageQuality: 75,
    maxImageDpi: 100,
  });

  const ratio = compressedPdf.byteLength / losslessPdf.byteLength;
  assert(
    compressedPdf.byteLength < losslessPdf.byteLength * 0.4,
    `expected imageQuality=75 + maxImageDpi=100 (${compressedPdf.byteLength} B) to be <40% of lossless (${losslessPdf.byteLength} B), ratio=${
      ratio.toFixed(3)
    }`,
  );
  const ascii = new TextDecoder("latin1").decode(compressedPdf);
  assert(
    ascii.includes("/DCTDecode"),
    "expected JPEG /DCTDecode stream when imageQuality=75 is enabled",
  );
});

Deno.test("v0.8.5: remote asset scraping (Accept header, CSS background-image, <picture>, headerTemplate <img>)", async () => {
  const png1x1 = makeSyntheticPhotoPng(8, 8);
  const seenPaths: string[] = [];
  const seenAccepts: string[] = [];

  const server = Deno.serve(
    { hostname: "127.0.0.1", port: 0, onListen: () => {} },
    (req) => {
      const url = new URL(req.url);
      seenPaths.push(url.pathname);
      const accept = req.headers.get("accept") ?? "";
      seenAccepts.push(accept);
      return new Response(new Uint8Array(png1x1), {
        headers: { "content-type": "image/png" },
      });
    },
  );

  try {
    const port = (server.addr as Deno.NetAddr).port;
    const base = `http://127.0.0.1:${port}`;
    const html = `
      <style>
        .hero { width: 80px; height: 40px; background-image: url('${base}/bg.png'); }
      </style>
      <div class="hero">BgBox</div>
      <picture>
        <source type="image/avif" srcset="${base}/skip-avif.avif 2x" />
        <source type="image/png" srcset="${base}/pic-1x.png 1x, ${base}/pic-2x.png 2x" />
        <img src="${base}/fallback.png" width="32" height="32" />
      </picture>
      <svg width="32" height="32" viewBox="0 0 32 32">
        <image href="${base}/svg-img.png" x="0" y="0" width="32" height="32" />
      </svg>
    `;
    const bytes = await pdf(html, {
      printBackground: true,
      displayHeaderFooter: true,
      margin: { top: "40px", bottom: "20px", left: "20px", right: "20px" },
      headerTemplate:
        `<div><img src="${base}/hdr-logo.png" width="16" height="16" /><span>Hdr</span></div>`,
      footerTemplate: `<div><span>Ftr</span></div>`,
      security: { allowedHosts: ["127.0.0.1"] },
    });

    assert(bytes.byteLength > 1000);
    assert(seenPaths.includes("/bg.png"), `missing CSS bg fetch: ${seenPaths}`);
    assert(
      seenPaths.includes("/pic-2x.png"),
      `missing <picture> best srcset fetch: ${seenPaths}`,
    );
    assert(
      !seenPaths.includes("/skip-avif.avif"),
      `must skip image/avif source: ${seenPaths}`,
    );
    assert(
      seenPaths.includes("/svg-img.png"),
      `missing <svg><image> fetch: ${seenPaths}`,
    );
    assert(
      seenPaths.includes("/hdr-logo.png"),
      `missing headerTemplate <img> fetch: ${seenPaths}`,
    );
    assert(
      seenAccepts.every((a) =>
        a.includes("image/webp") && !a.includes("image/avif")
      ),
      `expected Accept header with image/webp and no avif, got: ${
        JSON.stringify(seenAccepts)
      }`,
    );
  } finally {
    await server.shutdown();
  }
});
