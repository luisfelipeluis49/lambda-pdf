/**
 * Cross-runtime (Deno, Node.js, Bun, Web/Workers) I/O, base64, and streaming
 * helpers with zero top-level `node:*` imports.
 *
 * @module
 */

import type { AssetSecurityOptions } from "./types.ts";

/**
 * Optional HTTP headers and referrer configuration forwarded to `fetch()`.
 */
export interface FetchRequestOptions {
  /** Additional HTTP headers (e.g. from `page.setExtraHTTPHeaders` or `setUserAgent`). */
  headers?: Record<string, string>;
  /** Optional `Referer` header value (takes precedence over `headers`). */
  referer?: string;
  /** Optional `ReferrerPolicy` value forwarded to `fetch()`. */
  referrerPolicy?: string;
  /**
   * Optional per-URL header resolver invoked for each request and redirect
   * target (used to attach matching `Cookie` headers without leaking cookies
   * across hosts).
   */
  resolveHeaders?: (targetUrl: string) => Record<string, string> | undefined;
}

/** Default maximum HTTP redirects followed per fetch. */
export const DEFAULT_MAX_REDIRECTS: number = 3;

/** Default maximum byte size of a single fetched asset (10 MiB). */
export const DEFAULT_MAX_ASSET_BYTES: number = 10 * 1024 * 1024;

/** Default maximum cumulative byte size of all assets per render (25 MiB). */
export const DEFAULT_MAX_TOTAL_ASSET_BYTES: number = 25 * 1024 * 1024;

/** Default maximum number of external assets fetched per render. */
export const DEFAULT_MAX_ASSETS: number = 50;

/** Default maximum concurrent asset fetches per render. */
export const DEFAULT_MAX_CONCURRENCY: number = 6;

const utf8Decoder = new TextDecoder("utf-8", { fatal: false });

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

function normalizeHostname(raw: string): string {
  let host = raw.trim().toLowerCase();
  if (host.startsWith("[") && host.endsWith("]")) {
    host = host.slice(1, -1);
  }
  const zoneIdx = host.indexOf("%");
  if (zoneIdx !== -1) {
    host = host.slice(0, zoneIdx);
  }
  return host.replace(/\.+$/, "");
}

function parseIpv4Part(part: string): number | null {
  if (part.length === 0) {
    return null;
  }
  let val: number;
  if (/^0x[0-9a-f]+$/i.test(part)) {
    val = Number.parseInt(part.slice(2), 16);
  } else if (/^0[0-7]+$/.test(part)) {
    val = Number.parseInt(part, 8);
  } else if (/^(?:0|[1-9][0-9]*)$/.test(part)) {
    val = Number.parseInt(part, 10);
  } else {
    return null;
  }
  if (!Number.isSafeInteger(val) || val < 0) {
    return null;
  }
  return val;
}

function parseIpv4ToUint32(host: string): number | null {
  const parts = host.split(".");
  if (parts.length < 1 || parts.length > 4) {
    return null;
  }
  const vals: number[] = [];
  for (const part of parts) {
    const parsed = parseIpv4Part(part);
    if (parsed === null) {
      return null;
    }
    vals.push(parsed);
  }
  const lastIdx = vals.length - 1;
  for (let i = 0; i < lastIdx; i++) {
    if (vals[i] > 255) {
      return null;
    }
  }
  const maxLast = 256 ** (5 - vals.length);
  if (vals[lastIdx] >= maxLast) {
    return null;
  }
  let ip = vals[lastIdx];
  for (let i = 0; i < lastIdx; i++) {
    ip += vals[i] * (256 ** (3 - i));
  }
  return ip >>> 0;
}

function isPrivateIpv4(ip: number): boolean {
  const b0 = (ip >>> 24) & 0xff;
  const b1 = (ip >>> 16) & 0xff;
  const b2 = (ip >>> 8) & 0xff;

  // 0.0.0.0/8 ("this network")
  if (b0 === 0) return true;
  // 10.0.0.0/8 (RFC 1918)
  if (b0 === 10) return true;
  // 100.64.0.0/10 (Carrier-grade NAT / shared internal space)
  if (b0 === 100 && b1 >= 64 && b1 <= 127) return true;
  // 127.0.0.0/8 (loopback)
  if (b0 === 127) return true;
  // 169.254.0.0/16 (link-local & cloud IMDS 169.254.169.254)
  if (b0 === 169 && b1 === 254) return true;
  // 172.16.0.0/12 (RFC 1918)
  if (b0 === 172 && b1 >= 16 && b1 <= 31) return true;
  // 192.0.0.0/24 (IETF protocol assignments)
  if (b0 === 192 && b1 === 0 && b2 === 0) return true;
  // 192.168.0.0/16 (RFC 1918)
  if (b0 === 192 && b1 === 168) return true;
  // 198.18.0.0/15 (benchmarking / internal)
  if (b0 === 198 && (b1 === 18 || b1 === 19)) return true;
  // 224.0.0.0/4 (multicast) and 240.0.0.0/4 (reserved / broadcast)
  if (b0 >= 224) return true;

  return false;
}

function parseIpv6ToGroups(host: string): number[] | null {
  let addr = host;
  if (addr.includes(".")) {
    const lastColon = addr.lastIndexOf(":");
    if (lastColon === -1) {
      return null;
    }
    const v4 = parseIpv4ToUint32(addr.slice(lastColon + 1));
    if (v4 === null) {
      return null;
    }
    const hi = ((v4 >>> 16) & 0xffff).toString(16);
    const lo = (v4 & 0xffff).toString(16);
    addr = `${addr.slice(0, lastColon + 1)}${hi}:${lo}`;
  }

  const halves = addr.split("::");
  if (halves.length > 2) {
    return null;
  }

  const parseHalf = (segment: string): number[] | null => {
    if (segment === "") {
      return [];
    }
    const parts = segment.split(":");
    const nums: number[] = [];
    for (const part of parts) {
      if (!/^[0-9a-f]{1,4}$/i.test(part)) {
        return null;
      }
      nums.push(Number.parseInt(part, 16));
    }
    return nums;
  };

  const left = parseHalf(halves[0]);
  if (left === null) {
    return null;
  }

  if (halves.length === 1) {
    return left.length === 8 ? left : null;
  }

  const right = parseHalf(halves[1]);
  if (right === null) {
    return null;
  }

  const missing = 8 - (left.length + right.length);
  if (missing < 1) {
    return null;
  }

  return [...left, ...new Array<number>(missing).fill(0), ...right];
}

function isPrivateIpv6(groups: number[]): boolean {
  const allZeroPrefix6 = groups[0] === 0 &&
    groups[1] === 0 &&
    groups[2] === 0 &&
    groups[3] === 0 &&
    groups[4] === 0 &&
    groups[5] === 0;

  // Unspecified `::` and loopback `::1`
  if (
    allZeroPrefix6 && groups[6] === 0 && (groups[7] === 0 || groups[7] === 1)
  ) {
    return true;
  }
  // Unique Local Addresses `fc00::/7` (includes AWS IPv6 IMDS `fd00:ec2::254`)
  if ((groups[0] & 0xfe00) === 0xfc00) {
    return true;
  }
  // Link-local `fe80::/10`
  if ((groups[0] & 0xffc0) === 0xfe80) {
    return true;
  }
  // Deprecated site-local `fec0::/10`
  if ((groups[0] & 0xffc0) === 0xfec0) {
    return true;
  }
  // Multicast `ff00::/8`
  if ((groups[0] & 0xff00) === 0xff00) {
    return true;
  }
  // IPv4-mapped `::ffff:0:0/96` (covers `::ffff:169.254.169.254` & `::ffff:a9fe:a9fe`)
  if (
    groups[0] === 0 &&
    groups[1] === 0 &&
    groups[2] === 0 &&
    groups[3] === 0 &&
    groups[4] === 0 &&
    groups[5] === 0xffff
  ) {
    return isPrivateIpv4(((groups[6] << 16) | groups[7]) >>> 0);
  }
  // IPv4-translated `::ffff:0:0:0/96`
  if (
    groups[0] === 0 &&
    groups[1] === 0 &&
    groups[2] === 0 &&
    groups[3] === 0 &&
    groups[4] === 0xffff &&
    groups[5] === 0
  ) {
    return isPrivateIpv4(((groups[6] << 16) | groups[7]) >>> 0);
  }
  // IPv4-compatible `::/96`
  if (allZeroPrefix6) {
    return isPrivateIpv4(((groups[6] << 16) | groups[7]) >>> 0);
  }
  // NAT64 well-known prefix `64:ff9b::/96`
  if (
    groups[0] === 0x0064 &&
    groups[1] === 0xff9b &&
    groups[2] === 0 &&
    groups[3] === 0 &&
    groups[4] === 0 &&
    groups[5] === 0
  ) {
    return isPrivateIpv4(((groups[6] << 16) | groups[7]) >>> 0);
  }
  // 6to4 `2002::/16` (embedded IPv4 in groups[1..2])
  if (groups[0] === 0x2002) {
    return isPrivateIpv4(((groups[1] << 16) | groups[2]) >>> 0);
  }

  return false;
}

/**
 * Returns `true` if `hostname` targets a loopback, RFC 1918 private network,
 * link-local, cloud metadata (`169.254.169.254`, `fd00:ec2::254`,
 * `metadata.google.internal`), `.local`, or `.internal` host.
 */
export function isPrivateOrBlockedHost(hostname: string): boolean {
  const host = normalizeHostname(hostname);
  if (host === "") {
    return true;
  }

  if (
    host === "localhost" ||
    host.endsWith(".localhost") ||
    host === "ip6-localhost" ||
    host === "ip6-loopback" ||
    host === "metadata" ||
    host === "metadata.goog" ||
    host === "metadata.google.internal" ||
    host.endsWith(".local") ||
    host.endsWith(".internal")
  ) {
    return true;
  }

  if (host.includes(":")) {
    const groups = parseIpv6ToGroups(host);
    // Fail closed if an IPv6 literal cannot be parsed cleanly.
    return groups === null ? true : isPrivateIpv6(groups);
  }

  const ipv4 = parseIpv4ToUint32(host);
  if (ipv4 !== null) {
    return isPrivateIpv4(ipv4);
  }

  return false;
}

/**
 * Validates whether a URL is permitted under the provided
 * {@link AssetSecurityOptions}.
 *
 * By default:
 * - Only `http:` and `https:` URLs are permitted (`file:` requires
 *   `allowFileAccess: true`).
 * - Private/loopback/link-local/IMDS/internal hosts are blocked unless
 *   explicitly listed in `allowedHosts` or `blockPrivateIPs` is `false`.
 */
export function validateAssetUrl(
  url: string,
  options?: AssetSecurityOptions,
): boolean {
  let parsed: URL;
  try {
    parsed = new URL(url);
  } catch {
    return false;
  }

  if (parsed.protocol === "file:") {
    return options?.allowFileAccess === true;
  }

  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
    return false;
  }

  if (options?.allowNetwork === false) {
    return false;
  }

  const host = normalizeHostname(parsed.hostname);
  if (host === "") {
    return false;
  }

  if (options?.allowedHosts !== undefined) {
    for (const allowed of options.allowedHosts) {
      if (normalizeHostname(allowed) === host) {
        return true;
      }
    }
    return false;
  }

  const blockPrivate = options?.blockPrivateIPs ?? true;
  if (blockPrivate && isPrivateOrBlockedHost(host)) {
    return false;
  }

  return true;
}

function isRedirectStatus(status: number): boolean {
  return status === 301 || status === 302 || status === 303 ||
    status === 307 || status === 308;
}

async function readResponseBytesBounded(
  res: Response,
  url: string,
  maxBytes: number,
): Promise<Uint8Array> {
  const contentLengthHeader = res.headers.get("content-length");
  if (contentLengthHeader !== null) {
    const declared = Number(contentLengthHeader.trim());
    if (Number.isFinite(declared) && declared > maxBytes) {
      await res.body?.cancel().catch(() => {});
      throw new Error(
        `Asset "${url}" exceeds maximum allowed size of ${maxBytes} bytes (Content-Length: ${declared}).`,
      );
    }
  }

  if (!res.body) {
    const buf = new Uint8Array(await res.arrayBuffer());
    if (buf.byteLength > maxBytes) {
      throw new Error(
        `Asset "${url}" exceeds maximum allowed size of ${maxBytes} bytes.`,
      );
    }
    return buf;
  }

  const reader = res.body.getReader();
  const chunks: Uint8Array[] = [];
  let totalBytes = 0;
  try {
    while (true) {
      const { done, value } = await reader.read();
      if (done) {
        break;
      }
      if (value && value.byteLength > 0) {
        totalBytes += value.byteLength;
        if (totalBytes > maxBytes) {
          await reader.cancel().catch(() => {});
          throw new Error(
            `Asset "${url}" exceeds maximum allowed size of ${maxBytes} bytes.`,
          );
        }
        chunks.push(value);
      }
    }
  } finally {
    reader.releaseLock();
  }

  if (chunks.length === 0) {
    return new Uint8Array(0);
  }
  if (chunks.length === 1) {
    return chunks[0];
  }
  const merged = new Uint8Array(totalBytes);
  let offset = 0;
  for (const chunk of chunks) {
    merged.set(chunk, offset);
    offset += chunk.byteLength;
  }
  return merged;
}

const MODERN_BROWSER_USER_AGENT =
  "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36";

function isGoogleFontsCssUrl(url: string): boolean {
  try {
    return new URL(url).hostname.toLowerCase() === "fonts.googleapis.com";
  } catch {
    return false;
  }
}

const IMAGE_ACCEPT_HEADER =
  "image/webp,image/png,image/jpeg,image/svg+xml,image/gif,*/*;q=0.8";

const VALID_REFERRER_POLICIES: ReadonlySet<string> = new Set([
  "",
  "no-referrer",
  "no-referrer-when-downgrade",
  "origin",
  "origin-when-cross-origin",
  "same-origin",
  "strict-origin",
  "strict-origin-when-cross-origin",
  "unsafe-url",
]);

function setHeaderCaseInsensitive(
  target: Record<string, string>,
  key: string,
  value: string,
): void {
  const lower = key.toLowerCase();
  for (const existing of Object.keys(target)) {
    if (existing.toLowerCase() === lower) {
      delete target[existing];
    }
  }
  target[key] = value;
}

function hasHeaderCaseInsensitive(
  target: Record<string, string>,
  key: string,
): boolean {
  const lower = key.toLowerCase();
  for (const existing of Object.keys(target)) {
    if (existing.toLowerCase() === lower) {
      return true;
    }
  }
  return false;
}

function getHeaderCaseInsensitive(
  target: Record<string, string>,
  key: string,
): string | undefined {
  const lower = key.toLowerCase();
  for (const existing of Object.keys(target)) {
    if (existing.toLowerCase() === lower) {
      return target[existing];
    }
  }
  return undefined;
}

async function fetchBoundedBytes(
  url: string,
  signal?: AbortSignal,
  security?: AssetSecurityOptions,
  defaultHeaders?: Record<string, string>,
  requestOptions?: FetchRequestOptions,
): Promise<Uint8Array> {
  const networkPolicy: AssetSecurityOptions = {
    ...security,
    allowFileAccess: false,
  };
  const maxRedirects = Math.max(
    0,
    Math.floor(security?.maxRedirects ?? DEFAULT_MAX_REDIRECTS),
  );
  const maxAssetBytes = Math.max(
    0,
    Math.floor(security?.maxAssetBytes ?? DEFAULT_MAX_ASSET_BYTES),
  );

  let currentUrl = url;
  if (!validateAssetUrl(currentUrl, networkPolicy)) {
    throw new Error(
      `Blocked network fetch to disallowed URL "${currentUrl}".`,
    );
  }

  const normalizedReferrerPolicy = requestOptions?.referrerPolicy !== undefined
    ? requestOptions.referrerPolicy.trim().toLowerCase()
    : undefined;
  const referrerPolicy: ReferrerPolicy | undefined =
    normalizedReferrerPolicy !== undefined &&
      VALID_REFERRER_POLICIES.has(normalizedReferrerPolicy)
      ? (normalizedReferrerPolicy as ReferrerPolicy)
      : undefined;

  for (let redirectCount = 0;; redirectCount++) {
    const headers: Record<string, string> = {};
    if (defaultHeaders) {
      for (const [k, v] of Object.entries(defaultHeaders)) {
        setHeaderCaseInsensitive(headers, k, v);
      }
    }
    if (requestOptions?.headers) {
      for (const [k, v] of Object.entries(requestOptions.headers)) {
        setHeaderCaseInsensitive(headers, k, v);
      }
    }
    if (requestOptions?.resolveHeaders) {
      const perUrlHeaders = requestOptions.resolveHeaders(currentUrl);
      if (perUrlHeaders) {
        for (const [k, v] of Object.entries(perUrlHeaders)) {
          if (k.toLowerCase() === "cookie") {
            const existingCookie = getHeaderCaseInsensitive(headers, "cookie");
            const combined = existingCookie ? `${existingCookie}; ${v}` : v;
            setHeaderCaseInsensitive(headers, "Cookie", combined);
          } else {
            setHeaderCaseInsensitive(headers, k, v);
          }
        }
      }
    }
    if (requestOptions?.referer !== undefined) {
      setHeaderCaseInsensitive(headers, "Referer", requestOptions.referer);
    }
    if (
      isGoogleFontsCssUrl(currentUrl) &&
      !hasHeaderCaseInsensitive(headers, "user-agent")
    ) {
      setHeaderCaseInsensitive(
        headers,
        "User-Agent",
        MODERN_BROWSER_USER_AGENT,
      );
    }
    const hasHeaders = Object.keys(headers).length > 0;
    const res = await fetch(currentUrl, {
      redirect: "manual",
      ...(hasHeaders ? { headers } : {}),
      ...(referrerPolicy !== undefined ? { referrerPolicy } : {}),
      ...(signal ? { signal } : {}),
    });

    if (isRedirectStatus(res.status)) {
      const location = res.headers.get("location");
      await res.body?.cancel().catch(() => {});
      if (!location) {
        throw new Error(
          `Redirect response (${res.status}) missing Location header for "${currentUrl}".`,
        );
      }
      if (redirectCount >= maxRedirects) {
        throw new Error(
          `Exceeded maximum redirect count (${maxRedirects}) while fetching "${url}".`,
        );
      }
      let nextUrl: string;
      try {
        nextUrl = new URL(location, currentUrl).href;
      } catch {
        throw new Error(
          `Invalid redirect Location "${location}" from "${currentUrl}".`,
        );
      }
      if (!validateAssetUrl(nextUrl, networkPolicy)) {
        throw new Error(
          `Blocked redirect to disallowed URL "${nextUrl}".`,
        );
      }
      currentUrl = nextUrl;
      continue;
    }

    if (!res.ok) {
      await res.body?.cancel().catch(() => {});
      throw new Error(
        `Failed to fetch "${currentUrl}": ${res.status} ${res.statusText}`,
      );
    }

    return await readResponseBytesBounded(res, currentUrl, maxAssetBytes);
  }
}

/**
 * Fetches a URL and returns its response body as UTF-8 text, enforcing SSRF,
 * manual redirect re-validation, and streaming byte-size limits.
 */
export async function fetchText(
  url: string,
  signal?: AbortSignal,
  security?: AssetSecurityOptions,
  requestOptions?: FetchRequestOptions,
): Promise<string> {
  const bytes = await fetchBoundedBytes(
    url,
    signal,
    security,
    undefined,
    requestOptions,
  );
  return utf8Decoder.decode(bytes);
}

/**
 * Fetches a URL and returns its response body as a `Uint8Array`, enforcing
 * SSRF, manual redirect re-validation, and streaming byte-size limits.
 */
export async function fetchBytes(
  url: string,
  signal?: AbortSignal,
  security?: AssetSecurityOptions,
  requestOptions?: FetchRequestOptions,
): Promise<Uint8Array> {
  return await fetchBoundedBytes(
    url,
    signal,
    security,
    { Accept: IMAGE_ACCEPT_HEADER },
    requestOptions,
  );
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

interface NodeBufferConstructorLike {
  from(
    arrayBuffer: ArrayBufferLike,
    byteOffset?: number,
    length?: number,
  ): { toString(encoding: "base64"): string };
}

/**
 * Encodes a `Uint8Array` into a standard RFC 4648 base64 string using native
 * runtime encoders (`Buffer.from(...).toString("base64")` on Node.js/Bun,
 * ES2025 `Uint8Array.prototype.toBase64()` on Deno/modern V8) with a chunked
 * pure-JS fallback safe for large buffers.
 */
export function bytesToBase64(bytes: Uint8Array): string {
  const len = bytes.length;
  if (len === 0) {
    return "";
  }

  const nodeBuffer = (globalThis as { Buffer?: NodeBufferConstructorLike })
    .Buffer;
  if (typeof nodeBuffer?.from === "function") {
    return nodeBuffer
      .from(bytes.buffer, bytes.byteOffset, bytes.byteLength)
      .toString("base64");
  }

  const modernBytes = bytes as { toBase64?: () => string };
  if (typeof modernBytes.toBase64 === "function") {
    return modernBytes.toBase64();
  }

  if (typeof globalThis.btoa === "function") {
    // 12,288 bytes = exact multiple of 3 (no intermediate `=` padding) and safe
    // below JS engine call-stack argument limits for String.fromCharCode.apply.
    const step = 12_288;
    const parts: string[] = [];
    for (let offset = 0; offset < len; offset += step) {
      const slice = bytes.subarray(offset, Math.min(offset + step, len));
      parts.push(
        globalThis.btoa(
          String.fromCharCode.apply(null, slice as unknown as number[]),
        ),
      );
    }
    return parts.join("");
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
