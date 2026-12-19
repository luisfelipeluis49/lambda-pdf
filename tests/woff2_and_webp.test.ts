import assert from "node:assert/strict";
import { brotliCompressSync } from "node:zlib";
import puppeteer, { pdf } from "../mod.ts";

// Valid 1x1 lossless WebP (VP8L) image
const WEBP_1X1_B64 = "UklGRh4AAABXRUJQVlA4TBEAAAAvAAAAAAfQ//73v/+BiOh/AAA=";

// Build a valid minimal WOFF 1.0 wrapper around an existing embedded TTF so we
// test end-to-end WOFF decoding inside Wasm without external network flakiness.
function wrapTtfAsWoff1(ttfBytes: Uint8Array): Uint8Array {
  const view = new DataView(
    ttfBytes.buffer,
    ttfBytes.byteOffset,
    ttfBytes.byteLength,
  );
  const flavor = view.getUint32(0, false);
  const numTables = view.getUint16(4, false);
  const headerSize = 44;
  const dirSize = numTables * 20;
  let dataOffset = headerSize + dirSize;

  const entries: Array<{
    tag: number;
    offset: number;
    compLen: number;
    origLen: number;
    checksum: number;
    data: Uint8Array;
  }> = [];

  for (let i = 0; i < numTables; i++) {
    const recOff = 12 + i * 16;
    const tag = view.getUint32(recOff, false);
    const checksum = view.getUint32(recOff + 4, false);
    const origOff = view.getUint32(recOff + 8, false);
    const origLen = view.getUint32(recOff + 12, false);
    const rawTable = ttfBytes.subarray(origOff, origOff + origLen);
    // Store uncompressed (compLen === origLen is valid WOFF 1.0)
    entries.push({
      tag,
      offset: dataOffset,
      compLen: origLen,
      origLen,
      checksum,
      data: rawTable,
    });
    const pad = (4 - (origLen % 4)) % 4;
    dataOffset += origLen + pad;
  }

  const out = new Uint8Array(dataOffset);
  const outView = new DataView(out.buffer);
  // WOFF 1.0 header ("wOFf")
  outView.setUint32(0, 0x774f4666, false);
  outView.setUint32(4, flavor, false);
  outView.setUint32(8, dataOffset, false);
  outView.setUint16(12, numTables, false);
  outView.setUint16(14, 0, false);
  outView.setUint32(16, ttfBytes.byteLength, false);
  outView.setUint16(20, 1, false);
  outView.setUint16(22, 0, false);

  for (let i = 0; i < numTables; i++) {
    const e = entries[i];
    const dirOff = headerSize + i * 20;
    outView.setUint32(dirOff, e.tag, false);
    outView.setUint32(dirOff + 4, e.offset, false);
    outView.setUint32(dirOff + 8, e.compLen, false);
    outView.setUint32(dirOff + 12, e.origLen, false);
    outView.setUint32(dirOff + 16, e.checksum, false);
    out.set(e.data, e.offset);
  }
  return out;
}

const WOFF2_KNOWN_TAGS = [
  "cmap",
  "head",
  "hhea",
  "hmtx",
  "maxp",
  "name",
  "OS/2",
  "post",
  "cvt ",
  "fpgm",
  "glyf",
  "loca",
  "prep",
  "CFF ",
  "VORG",
  "EBDT",
  "EBLC",
  "gasp",
  "hdmx",
  "kern",
  "LTSH",
  "PCLT",
  "VDMX",
  "vhea",
  "vmtx",
  "BASE",
  "GDEF",
  "GPOS",
  "GSUB",
  "EBSC",
  "JSTF",
  "MATH",
  "CBDT",
  "CBLC",
  "COLR",
  "CPAL",
  "SVG ",
  "sbix",
  "acnt",
  "avar",
  "bdat",
  "bloc",
  "bsln",
  "cvar",
  "fdsc",
  "feat",
  "fmtx",
  "fvar",
  "gvar",
  "hsty",
  "just",
  "lcar",
  "mort",
  "morx",
  "opbd",
  "prop",
  "trak",
  "Zapf",
  "Silf",
  "Glat",
  "Gloc",
  "Feat",
  "Sill",
];

function encodeUIntBase128(value: number): number[] {
  const bytes: number[] = [];
  let v = value >>> 0;
  bytes.push(v & 0x7f);
  v >>>= 7;
  while (v > 0) {
    bytes.push((v & 0x7f) | 0x80);
    v >>>= 7;
  }
  bytes.reverse();
  return bytes;
}

// Build a valid WOFF 2.0 wrapper (null transform on glyf/loca, Brotli-compressed)
// around our Apache-2.0 embedded TTF to verify genuine WOFF2 decoding in Wasm.
function wrapTtfAsWoff2(ttfBytes: Uint8Array): Uint8Array {
  const view = new DataView(
    ttfBytes.buffer,
    ttfBytes.byteOffset,
    ttfBytes.byteLength,
  );
  const flavor = view.getUint32(0, false);
  const numTables = view.getUint16(4, false);

  const dirBytes: number[] = [];
  const rawChunks: Uint8Array[] = [];
  let totalUncompressed = 0;
  let totalSfntSize = 12 + numTables * 16;

  for (let i = 0; i < numTables; i++) {
    const recOff = 12 + i * 16;
    const tagStr = String.fromCharCode(
      ttfBytes[recOff],
      ttfBytes[recOff + 1],
      ttfBytes[recOff + 2],
      ttfBytes[recOff + 3],
    );
    const origOff = view.getUint32(recOff + 8, false);
    const origLen = view.getUint32(recOff + 12, false);
    const knownIdx = WOFF2_KNOWN_TAGS.indexOf(tagStr);
    // For glyf/loca, transformVersion=3 means null transform (raw bytes);
    // for all other tables, transformVersion=0 means null transform.
    const transformVer = tagStr === "glyf" || tagStr === "loca" ? 3 : 0;
    const flags = ((transformVer & 0x3) << 6) |
      (knownIdx >= 0 ? knownIdx : 63);
    dirBytes.push(flags);
    if (knownIdx < 0) {
      dirBytes.push(
        ttfBytes[recOff],
        ttfBytes[recOff + 1],
        ttfBytes[recOff + 2],
        ttfBytes[recOff + 3],
      );
    }
    dirBytes.push(...encodeUIntBase128(origLen));
    const slice = ttfBytes.subarray(origOff, origOff + origLen);
    rawChunks.push(slice);
    totalUncompressed += origLen;
    totalSfntSize += origLen + ((4 - (origLen % 4)) % 4);
  }

  const rawStream = new Uint8Array(totalUncompressed);
  let pos = 0;
  for (const chunk of rawChunks) {
    rawStream.set(chunk, pos);
    pos += chunk.byteLength;
  }
  const compressed = new Uint8Array(brotliCompressSync(rawStream));
  const unpaddedLen = 48 + dirBytes.length + compressed.byteLength;
  const totalLen = unpaddedLen + ((4 - (unpaddedLen % 4)) % 4);
  const out = new Uint8Array(totalLen);
  const outView = new DataView(out.buffer);

  // WOFF 2.0 48-byte header ("wOF2")
  outView.setUint32(0, 0x774f4632, false);
  outView.setUint32(4, flavor, false);
  outView.setUint32(8, totalLen, false);
  outView.setUint16(12, numTables, false);
  outView.setUint16(14, 0, false);
  outView.setUint32(16, totalSfntSize, false);
  outView.setUint32(20, compressed.byteLength, false);
  outView.setUint16(24, 1, false);
  outView.setUint16(26, 0, false);
  out.set(dirBytes, 48);
  out.set(compressed, 48 + dirBytes.length);
  return out;
}

Deno.test("renders WebP <img> data URIs as embedded PDF images", async () => {
  const html = `
    <!doctype html>
    <html>
      <body style="padding: 24px;">
        <h1>WebP Support</h1>
        <img src="data:image/webp;base64,${WEBP_1X1_B64}" width="64" height="64" />
      </body>
    </html>
  `;
  const bytes = await pdf(html, { format: "A4" });
  const raw = new TextDecoder("latin1").decode(bytes);
  assert.equal(raw.slice(0, 5), "%PDF-");
  const imgMatches = raw.match(/\/Subtype \/Image/g) ?? [];
  assert.ok(
    imgMatches.length >= 1,
    `Expected WebP image to be embedded in PDF, found ${imgMatches.length}`,
  );
});

Deno.test("decodes WOFF1 custom fonts via page.addFont() and renders PDF", async () => {
  const ttf = await Deno.readFile("assets/fonts/OpenSans-Regular.ttf");
  const woff1 = wrapTtfAsWoff1(ttf);
  assert.equal(new TextDecoder().decode(woff1.subarray(0, 4)), "wOFf");

  const browser = await puppeteer.launch();
  try {
    const page = await browser.newPage();
    page.addFont({ family: "TestWoffFont", data: woff1, weight: 400 });
    await page.setContent(
      `<p style="font-family: 'TestWoffFont', sans-serif; font-size: 18px;">Hello WOFF Font</p>`,
    );
    const bytes = await page.pdf({ format: "A4" });
    assert.equal(new TextDecoder().decode(bytes.subarray(0, 5)), "%PDF-");
    assert.ok(bytes.byteLength > 2000);
  } finally {
    await browser.close();
  }
});

Deno.test("decodes WOFF2 (Brotli) fonts via page.addFont() and inline @font-face data URI", async () => {
  const ttf = await Deno.readFile("assets/fonts/LiberationMono-Regular.ttf");
  const woff2 = wrapTtfAsWoff2(ttf);
  assert.equal(new TextDecoder().decode(woff2.subarray(0, 4)), "wOF2");
  assert.ok(woff2.byteLength < ttf.byteLength);

  // 1. Direct page.addFont() with WOFF2 bytes
  const browser = await puppeteer.launch();
  try {
    const page = await browser.newPage();
    page.addFont({ family: "TestWoff2Mono", data: woff2, weight: 400 });
    await page.setContent(
      `<p style="font-family: 'TestWoff2Mono', sans-serif; font-size: 18px;">Hello WOFF2 Font</p>`,
    );
    const bytes = await page.pdf({ format: "A4" });
    const raw = new TextDecoder("latin1").decode(bytes);
    assert.equal(raw.slice(0, 5), "%PDF-");
    // LiberationMono must be embedded in the PDF font dictionary
    assert.ok(
      raw.includes("LiberationMono"),
      "Expected decoded WOFF2 LiberationMono font to be embedded in PDF",
    );
  } finally {
    await browser.close();
  }

  // 2. Inline @font-face data:font/woff2;base64,... inside <style>
  let bin = "";
  for (let i = 0; i < woff2.byteLength; i++) {
    bin += String.fromCharCode(woff2[i]);
  }
  const b64 = btoa(bin);
  const bytes2 = await pdf(
    `<!doctype html><html><head><style>
      @font-face {
        font-family: 'InlineWoff2';
        src: url("data:font/woff2;base64,${b64}") format("woff2");
        font-weight: 400;
      }
      body { font-family: 'InlineWoff2', sans-serif; }
    </style></head><body><p>Inline @font-face WOFF2</p></body></html>`,
    { format: "A4" },
  );
  const raw2 = new TextDecoder("latin1").decode(bytes2);
  assert.equal(raw2.slice(0, 5), "%PDF-");
  assert.ok(
    raw2.includes("LiberationMono"),
    "Expected inline @font-face WOFF2 data URI font to be embedded in PDF",
  );
});
