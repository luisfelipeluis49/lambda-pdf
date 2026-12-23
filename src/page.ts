/**
 * Puppeteer-compatible `Page` class for configuring HTML content, styles,
 * media emulation, viewport, and rendering PDFs via WebAssembly.
 *
 * @module
 */

import { collectRemoteAssets } from "./assets.ts";
import {
  base64ToBytes,
  bytesToBase64,
  createPdfReadableStream,
  type FetchRequestOptions,
  fetchText,
  readTextFile,
  writeFileBytes,
} from "./io.ts";
import {
  parseCssLengthToPx,
  parsePageRanges,
  resolvePaperDimensionsPx,
  validateScale,
} from "./paper.ts";
import type {
  AssetSecurityOptions,
  CookieParam,
  CustomFontInput,
  FrameAddStyleTagOptions,
  GoToOptions,
  MediaFeature,
  NormalizedCustomFont,
  NormalizedPDFAttachment,
  NormalizedPDFEncryption,
  NormalizedRenderRequest,
  PDFAttachment,
  PDFEncryptionOptions,
  PDFOptions,
  PDFSignCallback,
  RenderWarningCallback,
  Viewport,
  WaitForOptions,
} from "./types.ts";
import { renderPdfWasm } from "./wasm_bridge.ts";

const DEFAULT_VIEWPORT: Readonly<Viewport> = { width: 800, height: 600 };
const DEFAULT_TIMEOUT_MS = 30_000;
const TITLE_TAG_RE = /<title\b[^>]*>([\s\S]*?)<\/title>/i;
const BYTE_RANGE_RE = /\/ByteRange\s*\[\s*(\d+)\s+(\d+)\s+(\d+)\s+(\d+)\s*\]/;

const textDecoder = new TextDecoder("utf-8", { fatal: false });
const textEncoder = new TextEncoder();
const latin1Decoder = new TextDecoder("latin1");

const HEX_CHARS = "0123456789ABCDEF";

function bytesToUpperHex(bytes: Uint8Array): string {
  let out = "";
  for (let i = 0; i < bytes.length; i++) {
    const b = bytes[i];
    out += HEX_CHARS[b >> 4] + HEX_CHARS[b & 0x0f];
  }
  return out;
}

function normalizeAttachments(
  attachments?: PDFAttachment[],
): NormalizedPDFAttachment[] | undefined {
  if (!attachments || attachments.length === 0) {
    return undefined;
  }
  return attachments.map((att) => {
    if (!att.name || att.name.trim() === "") {
      throw new TypeError("PDFAttachment.name must be a non-empty string.");
    }
    const raw = typeof att.data === "string"
      ? textEncoder.encode(att.data)
      : att.data;
    return {
      name: att.name,
      base64: bytesToBase64(raw),
      mimeType: att.mimeType ?? "application/octet-stream",
      ...(att.description !== undefined
        ? { description: att.description }
        : {}),
      relationship: att.relationship ?? "Alternative",
    };
  });
}

function normalizeEncryption(
  encryption?: PDFEncryptionOptions,
): NormalizedPDFEncryption | undefined {
  if (!encryption) {
    return undefined;
  }
  const perms = encryption.permissions;
  let printing: "none" | "low" | "high" = "high";
  if (perms?.printing === false) {
    printing = "none";
  } else if (perms?.printing === "lowResolution") {
    printing = "low";
  } else if (
    perms?.printing === true || perms?.printing === "highResolution"
  ) {
    printing = "high";
  }
  let randomSeedHex: string | undefined;
  if (typeof globalThis.crypto?.getRandomValues === "function") {
    const seed = new Uint8Array(64);
    globalThis.crypto.getRandomValues(seed);
    randomSeedHex = bytesToUpperHex(seed);
  }
  return {
    userPassword: encryption.userPassword ?? "",
    ownerPassword: encryption.ownerPassword ?? "",
    printing,
    modifying: perms?.modifying ?? false,
    copying: perms?.copying ?? false,
    annotating: perms?.annotating ?? false,
    ...(randomSeedHex !== undefined ? { randomSeedHex } : {}),
  };
}

async function applyExternalPdfSignature(
  pdfBytes: Uint8Array,
  sign: PDFSignCallback,
): Promise<Uint8Array> {
  // Scan the trailing 32 KB (where the incremental signature update lives).
  const tailStart = Math.max(0, pdfBytes.byteLength - 32_768);
  const tailText = latin1Decoder.decode(pdfBytes.subarray(tailStart));
  const match = BYTE_RANGE_RE.exec(tailText);
  if (!match) {
    throw new Error("Failed to locate /ByteRange placeholder in rendered PDF.");
  }
  const off0 = Number(match[1]);
  const len0 = Number(match[2]);
  const off1 = Number(match[3]);
  const len1 = Number(match[4]);

  if (
    off0 !== 0 ||
    len0 <= 0 ||
    off1 <= len0 + 2 ||
    off1 + len1 !== pdfBytes.byteLength ||
    pdfBytes[len0] !== 0x3c || // '<'
    pdfBytes[off1 - 1] !== 0x3e // '>'
  ) {
    throw new Error(
      `Invalid /ByteRange [${off0} ${len0} ${off1} ${len1}] for PDF of length ${pdfBytes.byteLength}.`,
    );
  }

  const payload = new Uint8Array(len0 + len1);
  payload.set(pdfBytes.subarray(0, len0), 0);
  payload.set(pdfBytes.subarray(off1, off1 + len1), len0);

  if (!globalThis.crypto?.subtle) {
    throw new Error(
      "WebCrypto crypto.subtle is required for PDFOptions.sign().",
    );
  }
  const digestBuf = await globalThis.crypto.subtle.digest("SHA-256", payload);
  const digestSha256 = new Uint8Array(digestBuf);

  const signatureBytes = await sign(digestSha256);
  if (!(signatureBytes instanceof Uint8Array)) {
    throw new TypeError(
      "PDFOptions.sign() must return a Uint8Array (or Promise<Uint8Array>).",
    );
  }

  const maxHexChars = (off1 - 1) - (len0 + 1);
  if (signatureBytes.byteLength * 2 > maxHexChars) {
    throw new RangeError(
      `Signature length (${signatureBytes.byteLength} bytes) exceeds reserved /Contents capacity (${
        Math.floor(maxHexChars / 2)
      } bytes).`,
    );
  }

  const hex = bytesToUpperHex(signatureBytes);
  const writeOffset = len0 + 1;
  for (let i = 0; i < hex.length; i++) {
    pdfBytes[writeOffset + i] = hex.charCodeAt(i);
  }
  return pdfBytes;
}

/**
 * Internal initialization options for {@link Page}.
 */
export interface PageInitOptions {
  /** Initial viewport for the page, or `null` to use the default 800x600 viewport. */
  viewport?: Viewport | null;
  /** Initial default timeout in milliseconds (`0` disables timeout). */
  defaultTimeout?: number;
  /** Default security and resource-limit policy for network and file asset fetches. */
  security?: AssetSecurityOptions;
  /** Default non-fatal diagnostic callback for warnings emitted by this page. */
  onWarning?: RenderWarningCallback;
}

interface StoredCookie {
  name: string;
  value: string;
  domain: string | null;
  hostOnly: boolean;
  path: string;
  secure: boolean;
  expires?: number;
}

function normalizeCookieDomain(raw: string): string {
  return raw.trim().replace(/^\.+/, "").toLowerCase();
}

function cookieMatchesUrl(cookie: StoredCookie, targetUrl: string): boolean {
  if (
    cookie.expires !== undefined &&
    cookie.expires !== -1 &&
    cookie.expires * 1000 <= Date.now()
  ) {
    return false;
  }
  let parsed: URL;
  try {
    parsed = new URL(targetUrl);
  } catch {
    return false;
  }
  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
    return false;
  }
  if (cookie.secure && parsed.protocol !== "https:") {
    return false;
  }
  if (cookie.domain !== null) {
    const reqHost = parsed.hostname.toLowerCase();
    if (cookie.hostOnly) {
      if (reqHost !== cookie.domain) {
        return false;
      }
    } else if (
      reqHost !== cookie.domain && !reqHost.endsWith(`.${cookie.domain}`)
    ) {
      return false;
    }
  }
  const cookiePath = cookie.path || "/";
  if (cookiePath !== "/") {
    const reqPath = parsed.pathname || "/";
    if (reqPath !== cookiePath) {
      const prefix = cookiePath.endsWith("/") ? cookiePath : `${cookiePath}/`;
      if (!reqPath.startsWith(prefix)) {
        return false;
      }
    }
  }
  return true;
}

function createAbortError(signal?: AbortSignal): Error {
  if (signal?.reason instanceof Error) {
    return signal.reason;
  }
  return new DOMException("The operation was aborted.", "AbortError");
}

function throwIfAborted(signal?: AbortSignal): void {
  if (signal?.aborted) {
    throw createAbortError(signal);
  }
}

function decodeDataUrl(url: string): string {
  const commaIdx = url.indexOf(",");
  if (commaIdx === -1) {
    throw new TypeError(`Invalid data URL: "${url}".`);
  }
  const header = url.slice(5, commaIdx);
  const payload = url.slice(commaIdx + 1);
  const isBase64 = /;base64(?:$|;)/i.test(header);
  if (isBase64) {
    const bytes = base64ToBytes(decodeURIComponent(payload));
    return textDecoder.decode(bytes);
  }
  return decodeURIComponent(payload);
}

function fileUrlToPath(fileUrl: string): string {
  const parsed = new URL(fileUrl);
  let pathname = decodeURIComponent(parsed.pathname);
  if (/^\/[A-Za-z]:\//.test(pathname)) {
    pathname = pathname.slice(1);
  }
  return pathname;
}

function createTimeoutController(
  timeoutMs: number,
  externalSignal?: AbortSignal,
): { controller: AbortController; cleanup: () => void } {
  const controller = new AbortController();
  let timerId: ReturnType<typeof setTimeout> | undefined;

  const onExternalAbort = (): void => {
    controller.abort(createAbortError(externalSignal));
  };

  if (externalSignal) {
    if (externalSignal.aborted) {
      controller.abort(createAbortError(externalSignal));
    } else {
      externalSignal.addEventListener("abort", onExternalAbort, { once: true });
    }
  }

  if (timeoutMs > 0 && !controller.signal.aborted) {
    timerId = setTimeout(() => {
      controller.abort(
        new Error(`Timed out after waiting ${timeoutMs}ms.`),
      );
    }, timeoutMs);
  }

  const cleanup = (): void => {
    if (timerId !== undefined) {
      clearTimeout(timerId);
      timerId = undefined;
    }
    if (externalSignal) {
      externalSignal.removeEventListener("abort", onExternalAbort);
    }
  };

  return { controller, cleanup };
}

/**
 * Puppeteer-compatible `Page` providing HTML loading, CSS/font injection,
 * media emulation, and PDF generation backed by Skia in WebAssembly.
 */
export class Page {
  private _html: string = "";
  private _url: string = "about:blank";
  private _closed: boolean = false;
  private _mediaType: "print" | "screen" | null = null;
  private _mediaFeatures: MediaFeature[] = [];
  private _viewport: Viewport;
  private _extraCss: string[] = [];
  private _customFonts: NormalizedCustomFont[] = [];
  private _defaultTimeout: number;
  private _defaultNavigationTimeout: number | null = null;
  private _security?: AssetSecurityOptions;
  private _onWarning?: RenderWarningCallback;
  private _extraHeaders: Record<string, string> = {};
  private _userAgent: string | null = null;
  private _cookies: StoredCookie[] = [];

  /**
   * Creates a new `Page` instance.
   *
   * Prefer {@link Browser.newPage} for Puppeteer-compatible workflows.
   */
  constructor(options?: PageInitOptions) {
    if (options?.viewport) {
      this._viewport = {
        ...options.viewport,
        width: options.viewport.width === 0
          ? DEFAULT_VIEWPORT.width
          : options.viewport.width,
        height: options.viewport.height === 0
          ? DEFAULT_VIEWPORT.height
          : options.viewport.height,
      };
    } else {
      this._viewport = { ...DEFAULT_VIEWPORT };
    }
    this._defaultTimeout = options?.defaultTimeout ?? DEFAULT_TIMEOUT_MS;
    this._security = options?.security ? { ...options.security } : undefined;
    this._onWarning = options?.onWarning;
  }

  private _buildCookieHeader(targetUrl: string): string | undefined {
    if (this._cookies.length === 0) {
      return undefined;
    }
    const pairs: string[] = [];
    for (const cookie of this._cookies) {
      if (cookieMatchesUrl(cookie, targetUrl)) {
        pairs.push(`${cookie.name}=${cookie.value}`);
      }
    }
    return pairs.length > 0 ? pairs.join("; ") : undefined;
  }

  private _buildFetchRequestOptions(
    overrides?: { referer?: string; referrerPolicy?: string },
  ): FetchRequestOptions | undefined {
    const hasExtra = Object.keys(this._extraHeaders).length > 0;
    const hasUa = this._userAgent !== null;
    const hasCookies = this._cookies.length > 0;
    const hasReferer = overrides?.referer !== undefined;
    const hasReferrerPolicy = overrides?.referrerPolicy !== undefined;

    if (
      !hasExtra && !hasUa && !hasCookies && !hasReferer && !hasReferrerPolicy
    ) {
      return undefined;
    }

    const headers: Record<string, string> = { ...this._extraHeaders };
    if (this._userAgent !== null) {
      // Remove any existing case-variant of User-Agent so setUserAgent wins cleanly.
      for (const k of Object.keys(headers)) {
        if (k.toLowerCase() === "user-agent") {
          delete headers[k];
        }
      }
      headers["User-Agent"] = this._userAgent;
    }

    const hasHeaders = Object.keys(headers).length > 0;
    return {
      ...(hasHeaders ? { headers } : {}),
      ...(hasReferer ? { referer: overrides!.referer } : {}),
      ...(hasReferrerPolicy
        ? { referrerPolicy: overrides!.referrerPolicy }
        : {}),
      ...(hasCookies
        ? {
          resolveHeaders: (
            targetUrl: string,
          ): Record<string, string> | undefined => {
            const cookieHeader = this._buildCookieHeader(targetUrl);
            return cookieHeader ? { Cookie: cookieHeader } : undefined;
          },
        }
        : {}),
    };
  }

  private _mergeSecurity(
    override?: AssetSecurityOptions,
  ): AssetSecurityOptions | undefined {
    if (!override) {
      return this._security;
    }
    if (!this._security) {
      return override;
    }
    return { ...this._security, ...override };
  }

  private _assertOpen(): void {
    if (this._closed) {
      throw new Error(
        "Protocol error: Target closed. Cannot operate on a closed Page.",
      );
    }
  }

  /**
   * Assigns HTML markup to the page.
   *
   * @param html - HTML markup to assign to the page.
   * @param options - Optional wait/abort configuration.
   */
  setContent(html: string, options?: WaitForOptions): Promise<void> {
    try {
      this._assertOpen();
      throwIfAborted(options?.signal);
      this._html = html;
      this._url = "about:blank";
      return Promise.resolve();
    } catch (err) {
      return Promise.reject(err);
    }
  }

  /**
   * Navigates the page to the given URL.
   *
   * Supports `about:blank`, `data:` (including base64 and percent-encoded),
   * `file://`, and `http(s)://` URLs.
   *
   * @param url - URL to navigate the page to.
   * @param options - Navigation options including `timeout` and `signal`.
   * @returns Always resolves to `null`.
   */
  async goto(url: string, options?: GoToOptions): Promise<null> {
    this._assertOpen();
    throwIfAborted(options?.signal);

    const trimmed = url.trim();
    const lower = trimmed.toLowerCase();

    if (lower === "about:blank") {
      this._url = "about:blank";
      this._html = "";
      return null;
    }

    if (lower.startsWith("data:")) {
      this._html = decodeDataUrl(trimmed);
      this._url = trimmed;
      return null;
    }

    if (lower.startsWith("file://")) {
      const security = this._mergeSecurity(options?.security);
      if (security?.allowFileAccess === false) {
        throw new Error(
          `Blocked file:// navigation in Page.goto(): "${url}".`,
        );
      }
      const path = fileUrlToPath(trimmed);
      this._html = await readTextFile(path);
      this._url = trimmed;
      return null;
    }

    if (lower.startsWith("http://") || lower.startsWith("https://")) {
      const security = this._mergeSecurity(options?.security);
      const timeoutMs = options?.timeout ??
        this._defaultNavigationTimeout ??
        this._defaultTimeout;
      const requestOptions = this._buildFetchRequestOptions({
        referer: options?.referer,
        referrerPolicy: options?.referrerPolicy,
      });
      const { controller, cleanup } = createTimeoutController(
        timeoutMs,
        options?.signal,
      );
      try {
        const html = await fetchText(
          trimmed,
          controller.signal,
          security,
          requestOptions,
        );
        throwIfAborted(controller.signal);
        this._html = html;
        this._url = trimmed;
        return null;
      } finally {
        cleanup();
      }
    }

    throw new Error(`Unsupported URL protocol in Page.goto(): "${url}".`);
  }

  /**
   * Adds a `<style>` or `<link rel="stylesheet">` equivalent into the page.
   *
   * @param options - Stylesheet source (`content`, `path`, or `url`).
   */
  async addStyleTag(options: FrameAddStyleTagOptions): Promise<void> {
    this._assertOpen();
    if (options.content !== undefined) {
      this._extraCss.push(options.content);
      return;
    }
    if (options.path !== undefined) {
      const css = await readTextFile(options.path);
      this._extraCss.push(css);
      return;
    }
    if (options.url !== undefined) {
      const security = this._mergeSecurity(options.security);
      const requestOptions = this._buildFetchRequestOptions();
      const { controller, cleanup } = createTimeoutController(
        this._defaultTimeout,
      );
      try {
        const css = await fetchText(
          options.url,
          controller.signal,
          security,
          requestOptions,
        );
        throwIfAborted(controller.signal);
        this._extraCss.push(css);
        return;
      } finally {
        cleanup();
      }
    }
    throw new TypeError(
      'Page.addStyleTag() requires one of "content", "path", or "url".',
    );
  }

  /**
   * Registers an additional custom font buffer (TTF/OTF) for use during PDF
   * rendering. Ideal for serverless/Lambda environments with bundled fonts.
   *
   * @param font - Custom font descriptor and raw font bytes.
   */
  addFont(font: CustomFontInput): void {
    this._assertOpen();
    this._customFonts.push({
      family: font.family,
      weight: font.weight ?? 400,
      ...(font.weightMax !== undefined ? { weightMax: font.weightMax } : {}),
      italic: font.italic ?? false,
      base64: bytesToBase64(font.data),
      ...(font.unicodeRanges !== undefined
        ? { unicodeRanges: font.unicodeRanges.map(([s, e]) => [s, e]) }
        : {}),
    });
  }

  /**
   * Changes the CSS media type of the page.
   *
   * Passing `null` or `undefined` disables media type emulation. Note that
   * {@link Page.pdf} uses `'print'` media unless `'screen'` is explicitly
   * emulated, matching Puppeteer's behavior.
   *
   * @param type - Media type to emulate (`'screen'`, `'print'`, or `null`).
   * @throws {TypeError} If an unsupported media type string is provided.
   */
  emulateMediaType(type?: "screen" | "print" | null): Promise<void> {
    try {
      this._assertOpen();
      if (
        type !== undefined &&
        type !== null &&
        type !== "screen" &&
        type !== "print"
      ) {
        throw new TypeError(
          `Unsupported media type "${
            String(type)
          }". Expected "screen", "print", or null.`,
        );
      }
      this._mediaType = type ?? null;
      return Promise.resolve();
    } catch (err) {
      return Promise.reject(err);
    }
  }

  /**
   * Emulates CSS media features such as `prefers-color-scheme` or
   * `prefers-reduced-motion`.
   *
   * @param features - List of media features to emulate, or `undefined` to clear.
   */
  emulateMediaFeatures(features?: MediaFeature[]): Promise<void> {
    try {
      this._assertOpen();
      this._mediaFeatures = features
        ? features.map((f) => ({ name: f.name, value: f.value }))
        : [];
      return Promise.resolve();
    } catch (err) {
      return Promise.reject(err);
    }
  }

  /**
   * Sets the viewport dimensions for the page. Passing `null` resets the
   * viewport to the default `800x600`.
   *
   * @param viewport - Target viewport or `null` to reset.
   */
  setViewport(viewport: Viewport | null): Promise<void> {
    try {
      this._assertOpen();
      if (viewport === null) {
        this._viewport = { ...DEFAULT_VIEWPORT };
        return Promise.resolve();
      }
      this._viewport = {
        ...viewport,
        width: viewport.width === 0 ? DEFAULT_VIEWPORT.width : viewport.width,
        height: viewport.height === 0
          ? DEFAULT_VIEWPORT.height
          : viewport.height,
      };
      return Promise.resolve();
    } catch (err) {
      return Promise.reject(err);
    }
  }

  /**
   * Returns the current viewport configuration of the page.
   */
  viewport(): Viewport | null {
    return { ...this._viewport };
  }

  /**
   * Changes the default maximum time in milliseconds for operations that
   * accept a `timeout` option. Pass `0` to disable timeouts.
   *
   * @param timeout - Timeout in milliseconds.
   */
  setDefaultTimeout(timeout: number): void {
    if (
      typeof timeout !== "number" || !Number.isFinite(timeout) || timeout < 0
    ) {
      throw new RangeError(
        `Invalid timeout "${timeout}": expected a finite non-negative number.`,
      );
    }
    this._defaultTimeout = timeout;
  }

  /**
   * Returns the current default timeout in milliseconds.
   */
  getDefaultTimeout(): number {
    return this._defaultTimeout;
  }

  /**
   * Changes the default maximum navigation time in milliseconds for
   * {@link Page.goto}. Pass `0` to disable navigation timeouts.
   *
   * @param timeout - Navigation timeout in milliseconds.
   */
  setDefaultNavigationTimeout(timeout: number): void {
    if (
      typeof timeout !== "number" || !Number.isFinite(timeout) || timeout < 0
    ) {
      throw new RangeError(
        `Invalid navigation timeout "${timeout}": expected a finite non-negative number.`,
      );
    }
    this._defaultNavigationTimeout = timeout;
  }

  /**
   * Configures extra HTTP headers sent on every HTTP(S) request initiated by
   * this page (`goto()`, `addStyleTag({ url })`, and remote subresource fetches
   * during `pdf()`).
   *
   * Replaces any previously set extra headers, matching Puppeteer semantics.
   *
   * @param headers - Map of HTTP header names to string values.
   */
  setExtraHTTPHeaders(headers: Record<string, string>): Promise<void> {
    try {
      this._assertOpen();
      const next: Record<string, string> = {};
      for (const [key, value] of Object.entries(headers)) {
        if (typeof value !== "string") {
          throw new TypeError(
            `Expected value of header "${key}" to be String, but "${typeof value}" is found.`,
          );
        }
        next[key] = value;
      }
      this._extraHeaders = next;
      return Promise.resolve();
    } catch (err) {
      return Promise.reject(err);
    }
  }

  /**
   * Sets the `User-Agent` header sent on HTTP(S) requests initiated by this
   * page (`goto()`, `addStyleTag({ url })`, and remote subresource fetches).
   *
   * @param userAgent - Specific `User-Agent` string to send.
   */
  setUserAgent(userAgent: string): Promise<void> {
    try {
      this._assertOpen();
      this._userAgent = userAgent;
      return Promise.resolve();
    } catch (err) {
      return Promise.reject(err);
    }
  }

  /**
   * Stores one or more cookies on this page so matching HTTP(S) requests
   * (`goto()`, `addStyleTag({ url })`, and subresource fetches) include them
   * via the `Cookie` request header.
   *
   * @param cookies - Cookies to set or update.
   */
  setCookie(...cookies: CookieParam[]): Promise<void> {
    try {
      this._assertOpen();
      for (const cookie of cookies) {
        if (!cookie || typeof cookie.name !== "string" || cookie.name === "") {
          throw new TypeError("Cookie name must be a non-empty string.");
        }
        let domain: string | null = null;
        let hostOnly = false;
        const path = cookie.path ?? "/";
        let secure = cookie.secure ?? false;

        if (cookie.domain !== undefined && cookie.domain.trim() !== "") {
          domain = normalizeCookieDomain(cookie.domain);
          hostOnly = !cookie.domain.trim().startsWith(".");
        } else {
          const sourceUrl = cookie.url ??
            (this._url.startsWith("http://") ||
                this._url.startsWith("https://")
              ? this._url
              : undefined);
          if (sourceUrl) {
            const parsed = new URL(sourceUrl);
            domain = parsed.hostname.toLowerCase();
            hostOnly = true;
            if (cookie.secure === undefined && parsed.protocol === "https:") {
              secure = false;
            }
          }
        }

        const stored: StoredCookie = {
          name: cookie.name,
          value: String(cookie.value ?? ""),
          domain,
          hostOnly,
          path,
          secure,
          ...(cookie.expires !== undefined ? { expires: cookie.expires } : {}),
        };

        const existingIdx = this._cookies.findIndex((c) =>
          c.name === stored.name &&
          c.domain === stored.domain &&
          c.path === stored.path
        );
        if (existingIdx !== -1) {
          this._cookies[existingIdx] = stored;
        } else {
          this._cookies.push(stored);
        }
      }
      return Promise.resolve();
    } catch (err) {
      return Promise.reject(err);
    }
  }

  /**
   * Puppeteer compatibility method for toggling JavaScript execution.
   *
   * Passing `false` is a clean no-op (JavaScript is never executed). Passing
   * `true` invokes `onWarning` with code `"javascript_unsupported"` explaining
   * that `@pdfs/lambda-pdf` renders HTML/CSS statically with Skia.
   *
   * @param enabled - Whether JavaScript execution was requested.
   */
  setJavaScriptEnabled(enabled: boolean): Promise<void> {
    try {
      this._assertOpen();
      if (enabled) {
        this._onWarning?.({
          code: "javascript_unsupported",
          message:
            "page.setJavaScriptEnabled(true) was called, but @pdfs/lambda-pdf renders HTML/CSS statically with Skia and does not execute client-side JavaScript. Pre-render dynamic markup on the server before calling setContent() or pdf().",
        });
      }
      return Promise.resolve();
    } catch (err) {
      return Promise.reject(err);
    }
  }

  /**
   * Returns the full HTML contents of the page.
   */
  content(): Promise<string> {
    try {
      this._assertOpen();
      return Promise.resolve(this._html);
    } catch (err) {
      return Promise.reject(err);
    }
  }

  /**
   * Returns the document title extracted from the page's `<title>` element.
   */
  title(): Promise<string> {
    try {
      this._assertOpen();
      const match = TITLE_TAG_RE.exec(this._html);
      return Promise.resolve(match ? match[1].trim() : "");
    } catch (err) {
      return Promise.reject(err);
    }
  }

  /**
   * Returns the current URL of the page.
   */
  url(): string {
    return this._url;
  }

  /**
   * Generates a PDF of the page with Puppeteer-compatible options.
   *
   * @param options - PDF rendering options.
   * @returns Complete PDF bytes as a `Uint8Array`.
   */
  async pdf(options: PDFOptions = {}): Promise<Uint8Array> {
    this._assertOpen();

    const scale = validateScale(options.scale);
    const { widthPx, heightPx, hasExplicitSize } = resolvePaperDimensionsPx(
      options,
    );
    const marginTopPx = parseCssLengthToPx(options.margin?.top, 0);
    const marginRightPx = parseCssLengthToPx(options.margin?.right, 0);
    const marginBottomPx = parseCssLengthToPx(options.margin?.bottom, 0);
    const marginLeftPx = parseCssLengthToPx(options.margin?.left, 0);

    const pageRanges = options.pageRanges ?? "";
    if (pageRanges.trim() !== "") {
      // Validate pageRanges syntax up-front before doing network or Wasm work.
      parsePageRanges(pageRanges, 1_000_000);
    }

    let imageQuality: number | undefined;
    if (options.imageQuality !== undefined) {
      if (
        typeof options.imageQuality !== "number" ||
        !Number.isFinite(options.imageQuality) ||
        options.imageQuality < 1 ||
        options.imageQuality > 101
      ) {
        throw new RangeError(
          `Invalid imageQuality "${options.imageQuality}": expected a number between 1 and 101.`,
        );
      }
      imageQuality = Math.round(options.imageQuality);
    }

    let maxImageDpi: number | undefined;
    if (options.maxImageDpi !== undefined) {
      if (
        typeof options.maxImageDpi !== "number" ||
        !Number.isFinite(options.maxImageDpi) ||
        options.maxImageDpi <= 0
      ) {
        throw new RangeError(
          `Invalid maxImageDpi "${options.maxImageDpi}": expected a positive finite number.`,
        );
      }
      maxImageDpi = options.maxImageDpi;
    }

    const maxMemoryBytes = options.maxMemoryBytes;
    if (
      maxMemoryBytes !== undefined &&
      !(Number.isSafeInteger(maxMemoryBytes) && maxMemoryBytes > 0)
    ) {
      throw new RangeError(
        `Invalid maxMemoryBytes "${maxMemoryBytes}": expected a positive integer.`,
      );
    }

    if (options.metadata?.pdfa && options.encryption) {
      throw new RangeError(
        "PDF/A conformance forbids PDF encryption (/Encrypt). Disable metadata.pdfa or omit encryption.",
      );
    }

    const attachments = normalizeAttachments(options.attachments);
    const encryption = normalizeEncryption(options.encryption);
    const hasSign = typeof options.sign === "function";

    const timeoutMs = options.timeout ?? this._defaultTimeout;
    const { controller, cleanup } = createTimeoutController(timeoutMs);

    try {
      throwIfAborted(controller.signal);

      // Puppeteer renders PDFs with 'print' CSS media unless 'screen' was
      // explicitly requested via page.emulateMediaType('screen').
      const mediaType: "print" | "screen" = this._mediaType === "screen"
        ? "screen"
        : "print";

      const waitForFonts = options.waitForFonts ?? true;
      const security = this._mergeSecurity(options.security);
      const onWarning = options.onWarning ?? this._onWarning;
      const requestOptions = this._buildFetchRequestOptions();
      const extraHtmlFragments: string[] = [];
      if (options.displayHeaderFooter) {
        if (options.headerTemplate) {
          extraHtmlFragments.push(options.headerTemplate);
        }
        if (options.footerTemplate) {
          extraHtmlFragments.push(options.footerTemplate);
        }
      }
      const assets = await collectRemoteAssets(
        this._html,
        this._extraCss,
        this._url,
        waitForFonts,
        controller.signal,
        security,
        extraHtmlFragments,
        requestOptions,
        onWarning,
      );

      throwIfAborted(controller.signal);

      const request: NormalizedRenderRequest = {
        html: this._html,
        widthPx,
        heightPx,
        scale,
        marginTopPx,
        marginRightPx,
        marginBottomPx,
        marginLeftPx,
        printBackground: options.printBackground ?? false,
        omitBackground: options.omitBackground ?? false,
        preferCssPageSize: options.preferCSSPageSize ?? false,
        landscape: options.landscape ?? false,
        hasExplicitSize,
        pageRanges,
        displayHeaderFooter: options.displayHeaderFooter ?? false,
        headerTemplate: options.headerTemplate ?? "",
        footerTemplate: options.footerTemplate ?? "",
        tagged: options.tagged ?? true,
        outline: options.outline ?? false,
        mediaType,
        mediaFeatures: this._mediaFeatures.map((f) => ({
          name: f.name,
          value: f.value,
        })),
        viewportWidthPx: this._viewport.width,
        viewportHeightPx: this._viewport.height,
        url: this._url,
        dateStr: new Date().toLocaleDateString("en-US"),
        extraCss: [...this._extraCss, ...assets.extraCss],
        images: assets.images,
        customFonts: [...this._customFonts, ...assets.customFonts],
        ...(imageQuality !== undefined ? { imageQuality } : {}),
        ...(maxImageDpi !== undefined ? { maxImageDpi } : {}),
        ...(options.metadata !== undefined
          ? {
            metadata: {
              ...(options.metadata.title !== undefined
                ? { title: options.metadata.title }
                : {}),
              ...(options.metadata.author !== undefined
                ? { author: options.metadata.author }
                : {}),
              ...(options.metadata.subject !== undefined
                ? { subject: options.metadata.subject }
                : {}),
              ...(options.metadata.keywords !== undefined
                ? { keywords: options.metadata.keywords }
                : {}),
              ...(options.metadata.creator !== undefined
                ? { creator: options.metadata.creator }
                : {}),
              ...(options.metadata.pdfa !== undefined
                ? { pdfa: options.metadata.pdfa }
                : {}),
              ...(options.metadata.pdfua !== undefined
                ? { pdfua: options.metadata.pdfua }
                : {}),
            },
          }
          : {}),
        ...(attachments !== undefined ? { attachments } : {}),
        ...(encryption !== undefined ? { encryption } : {}),
        ...(hasSign
          ? { reserveSignature: true, signatureContentsBytes: 8192 }
          : {}),
      };

      let bytes = await renderPdfWasm(request, onWarning, maxMemoryBytes);
      throwIfAborted(controller.signal);

      if (hasSign && options.sign) {
        bytes = await applyExternalPdfSignature(bytes, options.sign);
        throwIfAborted(controller.signal);
      }

      if (options.path !== undefined) {
        await writeFileBytes(options.path, bytes);
      }

      return bytes;
    } finally {
      cleanup();
    }
  }

  /**
   * Generates a PDF of the page and returns it as a Web `ReadableStream`.
   *
   * @param options - PDF rendering options.
   * @returns A readable stream yielding chunks of the generated PDF.
   */
  async createPDFStream(
    options?: PDFOptions,
  ): Promise<ReadableStream<Uint8Array>> {
    const bytes = await this.pdf(options);
    return createPdfReadableStream(bytes);
  }

  /**
   * Closes the page and releases references to its HTML, CSS, and font buffers.
   */
  close(): Promise<void> {
    this._closed = true;
    this._html = "";
    this._extraCss = [];
    this._customFonts = [];
    this._mediaFeatures = [];
    this._extraHeaders = {};
    this._userAgent = null;
    this._cookies = [];
    return Promise.resolve();
  }

  /**
   * Indicates whether the page has been closed.
   */
  isClosed(): boolean {
    return this._closed;
  }

  /**
   * Async disposal hook (`await using page = await browser.newPage()`).
   */
  async [Symbol.asyncDispose](): Promise<void> {
    await this.close();
  }
}
