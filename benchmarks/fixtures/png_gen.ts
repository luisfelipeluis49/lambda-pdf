/**
 * Pure-TypeScript, 100% synchronous, zero-dependency deterministic PNG encoder
 * and procedural image generators (barcode, brand logo, bar chart).
 *
 * Uses standard PNG with uncompressed DEFLATE stored blocks (RFC 1950 / RFC 1951)
 * so images are generated synchronously at module load time with identical output
 * across Deno, Node.js, Bun, and browsers.
 */

const PNG_SIGNATURE = new Uint8Array([137, 80, 78, 71, 13, 10, 26, 10]);

const CRC32_TABLE: Uint32Array = (() => {
  const table = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) {
      c = (c & 1) !== 0 ? (0xedb88320 ^ (c >>> 1)) : (c >>> 1);
    }
    table[n] = c >>> 0;
  }
  return table;
})();

function crc32(bytes: Uint8Array): number {
  let c = 0xffffffff;
  for (let i = 0; i < bytes.length; i++) {
    c = CRC32_TABLE[(c ^ bytes[i]) & 0xff] ^ (c >>> 8);
  }
  return (c ^ 0xffffffff) >>> 0;
}

function adler32(bytes: Uint8Array): number {
  let s1 = 1;
  let s2 = 0;
  for (let i = 0; i < bytes.length; i++) {
    s1 = (s1 + bytes[i]) % 65521;
    s2 = (s2 + s1) % 65521;
  }
  return ((s2 << 16) | s1) >>> 0;
}

function writeU32BE(buf: Uint8Array, offset: number, val: number): void {
  buf[offset] = (val >>> 24) & 0xff;
  buf[offset + 1] = (val >>> 16) & 0xff;
  buf[offset + 2] = (val >>> 8) & 0xff;
  buf[offset + 3] = val & 0xff;
}

function makeChunk(type: string, data: Uint8Array): Uint8Array {
  const chunk = new Uint8Array(12 + data.length);
  writeU32BE(chunk, 0, data.length);
  chunk[4] = type.charCodeAt(0);
  chunk[5] = type.charCodeAt(1);
  chunk[6] = type.charCodeAt(2);
  chunk[7] = type.charCodeAt(3);
  chunk.set(data, 8);
  const crc = crc32(chunk.subarray(4, 8 + data.length));
  writeU32BE(chunk, 8 + data.length, crc);
  return chunk;
}

function zlibStore(raw: Uint8Array): Uint8Array {
  const maxBlock = 65535;
  const blockCount = Math.max(1, Math.ceil(raw.length / maxBlock));
  const out = new Uint8Array(2 + raw.length + blockCount * 5 + 4);
  // Zlib header: CMF=0x78 (deflate, 32K window), FLG=0x01 (no dict, valid FCHECK)
  out[0] = 0x78;
  out[1] = 0x01;
  let inPos = 0;
  let outPos = 2;
  for (let b = 0; b < blockCount; b++) {
    const remaining = raw.length - inPos;
    const len = Math.min(maxBlock, remaining);
    const isFinal = b === blockCount - 1 ? 1 : 0;
    out[outPos++] = isFinal;
    out[outPos++] = len & 0xff;
    out[outPos++] = (len >>> 8) & 0xff;
    const nlen = len ^ 0xffff;
    out[outPos++] = nlen & 0xff;
    out[outPos++] = (nlen >>> 8) & 0xff;
    out.set(raw.subarray(inPos, inPos + len), outPos);
    inPos += len;
    outPos += len;
  }
  writeU32BE(out, outPos, adler32(raw));
  return out;
}

const B64_CHARS =
  "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

function uint8ToBase64(bytes: Uint8Array): string {
  let out = "";
  const len = bytes.length;
  let i = 0;
  for (; i + 2 < len; i += 3) {
    const n = (bytes[i] << 16) | (bytes[i + 1] << 8) | bytes[i + 2];
    out += B64_CHARS[(n >>> 18) & 63] +
      B64_CHARS[(n >>> 12) & 63] +
      B64_CHARS[(n >>> 6) & 63] +
      B64_CHARS[n & 63];
  }
  if (i < len) {
    const a = bytes[i];
    const b = i + 1 < len ? bytes[i + 1] : 0;
    const n = (a << 16) | (b << 8);
    out += B64_CHARS[(n >>> 18) & 63] + B64_CHARS[(n >>> 12) & 63];
    out += i + 1 < len ? B64_CHARS[(n >>> 6) & 63] : "=";
    out += "=";
  }
  return out;
}

/**
 * Synchronously encodes an RGBA pixel buffer (`width * height * 4` bytes) into
 * a deterministic `"data:image/png;base64,..."` URI.
 */
export function encodePngRgbaSync(
  width: number,
  height: number,
  rgba: Uint8Array,
): string {
  if (rgba.length !== width * height * 4) {
    throw new Error(
      `RGBA buffer length mismatch: expected ${
        width * height * 4
      }, got ${rgba.length}`,
    );
  }

  const ihdrData = new Uint8Array(13);
  writeU32BE(ihdrData, 0, width);
  writeU32BE(ihdrData, 4, height);
  ihdrData[8] = 8; // bit depth
  ihdrData[9] = 6; // RGBA
  ihdrData[10] = 0; // compression
  ihdrData[11] = 0; // filter
  ihdrData[12] = 0; // interlace

  const rowStride = width * 4;
  const raw = new Uint8Array(height * (1 + rowStride));
  for (let y = 0; y < height; y++) {
    const dst = y * (1 + rowStride);
    raw[dst] = 0; // filter type: None
    raw.set(rgba.subarray(y * rowStride, (y + 1) * rowStride), dst + 1);
  }

  const ihdr = makeChunk("IHDR", ihdrData);
  const idat = makeChunk("IDAT", zlibStore(raw));
  const iend = makeChunk("IEND", new Uint8Array(0));

  const png = new Uint8Array(
    PNG_SIGNATURE.length + ihdr.length + idat.length + iend.length,
  );
  let offset = 0;
  png.set(PNG_SIGNATURE, offset);
  offset += PNG_SIGNATURE.length;
  png.set(ihdr, offset);
  offset += ihdr.length;
  png.set(idat, offset);
  offset += idat.length;
  png.set(iend, offset);

  return `data:image/png;base64,${uint8ToBase64(png)}`;
}

function setPixel(
  rgba: Uint8Array,
  width: number,
  height: number,
  x: number,
  y: number,
  r: number,
  g: number,
  b: number,
  a = 255,
): void {
  if (x < 0 || y < 0 || x >= width || y >= height) return;
  const idx = (y * width + x) * 4;
  rgba[idx] = r;
  rgba[idx + 1] = g;
  rgba[idx + 2] = b;
  rgba[idx + 3] = a;
}

function fillRect(
  rgba: Uint8Array,
  width: number,
  height: number,
  x0: number,
  y0: number,
  w: number,
  h: number,
  r: number,
  g: number,
  b: number,
  a = 255,
): void {
  const xEnd = Math.min(width, Math.max(0, Math.round(x0 + w)));
  const yEnd = Math.min(height, Math.max(0, Math.round(y0 + h)));
  const xStart = Math.max(0, Math.round(x0));
  const yStart = Math.max(0, Math.round(y0));
  for (let y = yStart; y < yEnd; y++) {
    for (let x = xStart; x < xEnd; x++) {
      setPixel(rgba, width, height, x, y, r, g, b, a);
    }
  }
}

/**
 * Generates a crisp, deterministic black-and-white linear barcode PNG.
 */
export function generateBarcodePng(
  code: string,
  width = 280,
  height = 56,
): string {
  const rgba = new Uint8Array(width * height * 4);
  // White background
  fillRect(rgba, width, height, 0, 0, width, height, 255, 255, 255, 255);

  // Build deterministic bar pattern from code characters (start guard + payload + stop guard)
  const bits: number[] = [1, 0, 1, 1, 0];
  for (let i = 0; i < code.length; i++) {
    const ch = code.charCodeAt(i);
    for (let b = 0; b < 7; b++) {
      const bit = ((ch * 31 + b * 17 + i * 7) >>> (b % 5)) & 1;
      bits.push(bit);
    }
    bits.push(0);
  }
  bits.push(1, 1, 0, 1, 0, 1);

  const quietX = Math.max(8, Math.floor(width * 0.04));
  const usableW = width - quietX * 2;
  const padY = 4;
  const barH = height - padY * 2;

  for (let x = 0; x < usableW; x++) {
    const bitIdx = Math.floor((x * bits.length) / usableW);
    if (bits[bitIdx] === 1) {
      fillRect(rgba, width, height, quietX + x, padY, 1, barH, 15, 23, 42, 255);
    }
  }

  return encodePngRgbaSync(width, height, rgba);
}

/**
 * Generates a crisp geometric blue/cyan brand badge icon PNG.
 */
export function generateBrandLogoPng(size = 64): string {
  const rgba = new Uint8Array(size * size * 4);
  const cx = (size - 1) / 2;
  const cy = (size - 1) / 2;
  const cornerR = Math.max(6, Math.floor(size * 0.18));

  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      // Rounded-square mask
      const dx = Math.max(0, Math.abs(x - cx) - (size / 2 - cornerR));
      const dy = Math.max(0, Math.abs(y - cy) - (size / 2 - cornerR));
      const dist = Math.hypot(dx, dy);
      if (dist > cornerR) {
        setPixel(rgba, size, size, x, y, 0, 0, 0, 0);
        continue;
      }

      // Diagonal navy-to-cyan gradient
      const t = (x + y) / (2 * size);
      const r = Math.round(14 + t * 8);
      const g = Math.round(58 + t * 130);
      const b = Math.round(138 + t * 96);
      setPixel(rgba, size, size, x, y, r, g, b, 255);
    }
  }

  // Crisp white geometric lambda/chevron emblem in center
  const s = size;
  for (let y = Math.floor(s * 0.22); y < Math.floor(s * 0.78); y++) {
    const ny = (y - s * 0.22) / (s * 0.56); // 0..1
    const leftX = Math.round(s * (0.50 - ny * 0.24));
    const rightX = Math.round(s * (0.50 + ny * 0.24));
    const stroke = Math.max(3, Math.round(s * 0.1));
    fillRect(rgba, s, s, leftX - stroke / 2, y, stroke, 1, 255, 255, 255, 255);
    fillRect(
      rgba,
      s,
      s,
      rightX - stroke / 2,
      y,
      stroke,
      1,
      224,
      242,
      254,
      255,
    );
  }
  // Horizontal accent bar
  fillRect(
    rgba,
    s,
    s,
    Math.round(s * 0.34),
    Math.round(s * 0.62),
    Math.round(s * 0.32),
    Math.max(3, Math.round(s * 0.08)),
    56,
    189,
    248,
    255,
  );

  return encodePngRgbaSync(size, size, rgba);
}

const CHART_PALETTE: ReadonlyArray<readonly [number, number, number]> = [
  [37, 99, 235], // blue-600
  [14, 165, 233], // sky-500
  [16, 185, 129], // emerald-500
  [99, 102, 241], // indigo-500
  [245, 158, 11], // amber-500
  [236, 72, 153], // pink-500
];

/**
 * Generates a crisp multi-bar chart PNG with background gridlines, axes, and
 * colored bars.
 */
export function generateBarChartPng(
  values: readonly number[],
  width = 420,
  height = 160,
): string {
  const rgba = new Uint8Array(width * height * 4);
  // Light card background (#f8fafc)
  fillRect(rgba, width, height, 0, 0, width, height, 248, 250, 252, 255);

  // Subtle 1px border (#cbd5e1)
  fillRect(rgba, width, height, 0, 0, width, 1, 203, 213, 225, 255);
  fillRect(rgba, width, height, 0, height - 1, width, 1, 203, 213, 225, 255);
  fillRect(rgba, width, height, 0, 0, 1, height, 203, 213, 225, 255);
  fillRect(rgba, width, height, width - 1, 0, 1, height, 203, 213, 225, 255);

  const padLeft = 28;
  const padRight = 18;
  const padTop = 16;
  const padBottom = 22;
  const plotW = width - padLeft - padRight;
  const plotH = height - padTop - padBottom;

  // Horizontal gridlines (4 levels)
  for (let g = 0; g <= 4; g++) {
    const gy = padTop + Math.round((plotH * g) / 4);
    fillRect(rgba, width, height, padLeft, gy, plotW, 1, 226, 232, 240, 255);
  }

  // Y-axis & X-axis (#475569)
  fillRect(rgba, width, height, padLeft, padTop, 2, plotH, 71, 85, 105, 255);
  fillRect(
    rgba,
    width,
    height,
    padLeft,
    padTop + plotH,
    plotW,
    2,
    71,
    85,
    105,
    255,
  );

  if (values.length > 0) {
    const maxVal = Math.max(1, ...values.map((v) => Math.max(0, v)));
    const slotW = plotW / values.length;
    const barW = Math.max(6, Math.floor(slotW * 0.62));

    for (let i = 0; i < values.length; i++) {
      const v = Math.max(0, values[i]);
      const barH = Math.max(2, Math.round((v / maxVal) * (plotH - 6)));
      const bx = padLeft + Math.round(i * slotW + (slotW - barW) / 2);
      const by = padTop + plotH - barH;
      const [r, g, b] = CHART_PALETTE[i % CHART_PALETTE.length];

      fillRect(rgba, width, height, bx, by, barW, barH, r, g, b, 255);
      // Crisp darker top cap for visual definition
      fillRect(
        rgba,
        width,
        height,
        bx,
        by,
        barW,
        Math.min(3, barH),
        Math.max(0, r - 35),
        Math.max(0, g - 35),
        Math.max(0, b - 35),
        255,
      );
    }
  }

  return encodePngRgbaSync(width, height, rgba);
}
