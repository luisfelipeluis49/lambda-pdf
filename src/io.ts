/**
 * Cross-runtime (Deno, Node.js, Bun, Web/Workers) I/O, base64, and streaming
 * helpers with zero top-level `node:*` imports.
 *
 * @module
 */

interface DenoFsLike {
  writeFile?: (path: string, data: Uint8Array) => Promise<void>;
  readTextFile?: (path: string) => Promise<string>;
  readFile?: (path: string) => Promise<Uint8Array>;
}

interface NodeFsPromisesLike {
  writeFile(path: string, data: Uint8Array): Promise<void>;
  readFile(path: string, encoding: "utf8"): Promise<string>;
  readFile(path: string): Promise<Uint8Array>;
}

function getDenoFs(): DenoFsLike | undefined {
  const g = globalThis as { Deno?: DenoFsLike };
  return g.Deno;
}

async function loadNodeFs(): Promise<NodeFsPromisesLike> {
  try {
    // Use an indirect specifier so edge bundlers (Wrangler / esbuild) do not
    // fail statically when `nodejs_compat` is disabled.
    const nodeFsSpec = "node:" + "fs/promises";
    return (await import(nodeFsSpec)) as NodeFsPromisesLike;
  } catch (cause) {
    throw new Error(
      "Filesystem access is not available in this runtime (neither Deno nor node:fs/promises was found).",
      { cause },
    );
  }
}

/**
 * Writes raw bytes to a file path across Deno, Node.js, and Bun.
 */
export async function writeFileBytes(
  path: string,
  data: Uint8Array,
): Promise<void> {
  const deno = getDenoFs();
  if (deno?.writeFile) {
    await deno.writeFile(path, data);
    return;
  }
  const fs = await loadNodeFs();
  await fs.writeFile(path, data);
}

/**
 * Reads a UTF-8 text file across Deno, Node.js, and Bun.
 */
export async function readTextFile(path: string): Promise<string> {
  const deno = getDenoFs();
  if (deno?.readTextFile) {
    return await deno.readTextFile(path);
  }
  const fs = await loadNodeFs();
  return await fs.readFile(path, "utf8");
}

/**
 * Reads raw bytes from a file path across Deno, Node.js, and Bun.
 */
export async function readFileBytes(path: string): Promise<Uint8Array> {
  const deno = getDenoFs();
  if (deno?.readFile) {
    return await deno.readFile(path);
  }
  const fs = await loadNodeFs();
  const data = await fs.readFile(path);
  return new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
}

/**
 * Fetches a URL and returns its response body as UTF-8 text.
 */
export async function fetchText(
  url: string,
  signal?: AbortSignal,
): Promise<string> {
  const res = await fetch(url, signal ? { signal } : undefined);
  if (!res.ok) {
    throw new Error(
      `Failed to fetch "${url}": ${res.status} ${res.statusText}`,
    );
  }
  return await res.text();
}

/**
 * Fetches a URL and returns its response body as a `Uint8Array`.
 */
export async function fetchBytes(
  url: string,
  signal?: AbortSignal,
): Promise<Uint8Array> {
  const res = await fetch(url, signal ? { signal } : undefined);
  if (!res.ok) {
    throw new Error(
      `Failed to fetch "${url}": ${res.status} ${res.statusText}`,
    );
  }
  return new Uint8Array(await res.arrayBuffer());
}

const BASE64_ALPHABET =
  "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

const BASE64_DECODE_TABLE: Uint8Array = (() => {
  const table = new Uint8Array(128);
  table.fill(255);
  for (let i = 0; i < BASE64_ALPHABET.length; i++) {
    table[BASE64_ALPHABET.charCodeAt(i)] = i;
  }
  return table;
})();

/**
 * Encodes a `Uint8Array` into a standard RFC 4648 base64 string using chunked
 * assembly (safe for large buffers without spread-argument stack overflows).
 */
export function bytesToBase64(bytes: Uint8Array): string {
  const len = bytes.length;
  if (len === 0) {
    return "";
  }

  // Process in 3072-byte chunks (multiple of 3) to keep intermediate strings small.
  const chunkByteSize = 3072;
  const chunks: string[] = [];

  for (let offset = 0; offset < len; offset += chunkByteSize) {
    const end = Math.min(offset + chunkByteSize, len);
    let part = "";
    let i = offset;

    for (; i + 2 < end; i += 3) {
      const triple = (bytes[i] << 16) | (bytes[i + 1] << 8) | bytes[i + 2];
      part += BASE64_ALPHABET[(triple >> 18) & 63] +
        BASE64_ALPHABET[(triple >> 12) & 63] +
        BASE64_ALPHABET[(triple >> 6) & 63] +
        BASE64_ALPHABET[triple & 63];
    }

    const remaining = end - i;
    if (remaining === 1) {
      const b0 = bytes[i];
      part += BASE64_ALPHABET[(b0 >> 2) & 63] +
        BASE64_ALPHABET[(b0 & 3) << 4] +
        "==";
    } else if (remaining === 2) {
      const b0 = bytes[i];
      const b1 = bytes[i + 1];
      part += BASE64_ALPHABET[(b0 >> 2) & 63] +
        BASE64_ALPHABET[((b0 & 3) << 4) | (b1 >> 4)] +
        BASE64_ALPHABET[(b1 & 15) << 2] +
        "=";
    }

    chunks.push(part);
  }

  return chunks.join("");
}

/**
 * Decodes a standard RFC 4648 base64 string into a `Uint8Array`.
 *
 * Ignores ASCII whitespace.
 *
 * @throws {TypeError} If the input contains invalid base64 characters or length.
 */
export function base64ToBytes(b64: string): Uint8Array {
  const clean = b64.replace(/[\t\n\f\r ]+/g, "");
  const len = clean.length;
  if (len === 0) {
    return new Uint8Array(0);
  }
  if (len % 4 !== 0) {
    throw new TypeError(
      "Invalid base64 string: length must be a multiple of 4.",
    );
  }

  let padding = 0;
  if (clean.charCodeAt(len - 1) === 61) {
    padding++;
    if (clean.charCodeAt(len - 2) === 61) {
      padding++;
    }
  }

  const outLen = (len / 4) * 3 - padding;
  const out = new Uint8Array(outLen);
  let outOffset = 0;

  for (let i = 0; i < len; i += 4) {
    const c0 = clean.charCodeAt(i);
    const c1 = clean.charCodeAt(i + 1);
    const c2 = clean.charCodeAt(i + 2);
    const c3 = clean.charCodeAt(i + 3);

    const v0 = c0 < 128 ? BASE64_DECODE_TABLE[c0] : 255;
    const v1 = c1 < 128 ? BASE64_DECODE_TABLE[c1] : 255;
    const isPad2 = c2 === 61 && i + 4 === len;
    const isPad3 = c3 === 61 && i + 4 === len;
    const v2 = isPad2 ? 0 : c2 < 128 ? BASE64_DECODE_TABLE[c2] : 255;
    const v3 = isPad3 ? 0 : c3 < 128 ? BASE64_DECODE_TABLE[c3] : 255;

    if (
      v0 === 255 || v1 === 255 || v2 === 255 || v3 === 255 ||
      (isPad2 && !isPad3)
    ) {
      throw new TypeError("Invalid base64 string: unexpected character.");
    }

    const triple = (v0 << 18) | (v1 << 12) | (v2 << 6) | v3;
    out[outOffset++] = (triple >> 16) & 255;
    if (!isPad2) {
      out[outOffset++] = (triple >> 8) & 255;
    }
    if (!isPad3) {
      out[outOffset++] = triple & 255;
    }
  }

  return out;
}

/**
 * Wraps PDF bytes in a backpressure-aware Web `ReadableStream<Uint8Array>`.
 *
 * @param bytes - Complete PDF byte buffer.
 * @param chunkSize - Maximum bytes emitted per chunk (default `65536`).
 * @throws {RangeError} If `chunkSize` is not a positive integer.
 */
export function createPdfReadableStream(
  bytes: Uint8Array,
  chunkSize: number = 65_536,
): ReadableStream<Uint8Array> {
  if (!Number.isInteger(chunkSize) || chunkSize <= 0) {
    throw new RangeError(
      `Invalid chunkSize "${chunkSize}": expected a positive integer.`,
    );
  }

  let offset = 0;
  return new ReadableStream<Uint8Array>({
    pull(controller: ReadableStreamDefaultController<Uint8Array>): void {
      if (offset >= bytes.byteLength) {
        controller.close();
        return;
      }
      const end = Math.min(offset + chunkSize, bytes.byteLength);
      controller.enqueue(bytes.subarray(offset, end));
      offset = end;
      if (offset >= bytes.byteLength) {
        controller.close();
      }
    },
  });
}
