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
  CustomFontInput,
  FrameAddStyleTagOptions,
  GoToOptions,
  MediaFeature,
  NormalizedCustomFont,
  NormalizedRenderRequest,
  PDFOptions,
  Viewport,
  WaitForOptions,
} from "./types.ts";
import { renderPdfWasm } from "./wasm_bridge.ts";

const DEFAULT_VIEWPORT: Readonly<Viewport> = { width: 800, height: 600 };
const DEFAULT_TIMEOUT_MS = 30_000;
const TITLE_TAG_RE = /<title\b[^>]*>([\s\S]*?)<\/title>/i;

const textDecoder = new TextDecoder("utf-8", { fatal: false });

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
  private _security?: AssetSecurityOptions;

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
      const timeoutMs = options?.timeout ?? this._defaultTimeout;
      const { controller, cleanup } = createTimeoutController(
        timeoutMs,
        options?.signal,
      );
      try {
        const html = await fetchText(trimmed, controller.signal, security);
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
      const { controller, cleanup } = createTimeoutController(
        this._defaultTimeout,
      );
      try {
        const css = await fetchText(options.url, controller.signal, security);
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
            },
          }
          : {}),
      };

      const bytes = await renderPdfWasm(request);
      throwIfAborted(controller.signal);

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
