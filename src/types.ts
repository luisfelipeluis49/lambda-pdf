/**
 * Puppeteer-compatible TypeScript types and internal render payload contracts
 * for `@pdfs/lambda-pdf`.
 *
 * All exported types are explicitly written to comply with JSR's "no slow types"
 * requirement.
 *
 * @module
 */

/**
 * Lowercase paper format names supported when printing a PDF.
 */
export type LowerCasePaperFormat =
  | "letter"
  | "legal"
  | "tabloid"
  | "ledger"
  | "a0"
  | "a1"
  | "a2"
  | "a3"
  | "a4"
  | "a5"
  | "a6";

/**
 * All valid paper format types when printing a PDF.
 *
 * The sizes of each format are as follows:
 * - `Letter`: 8.5in x 11in / 21.59cm x 27.94cm
 * - `Legal`: 8.5in x 14in / 21.59cm x 35.56cm
 * - `Tabloid`: 11in x 17in / 27.94cm x 43.18cm
 * - `Ledger`: 17in x 11in / 43.18cm x 27.94cm
 * - `A0`: 33.1102in x 46.811in / 84.1cm x 118.9cm
 * - `A1`: 23.3858in x 33.1102in / 59.4cm x 84.1cm
 * - `A2`: 16.5354in x 23.3858in / 42cm x 59.4cm
 * - `A3`: 11.6929in x 16.5354in / 29.7cm x 42cm
 * - `A4`: 8.2677in x 11.6929in / 21cm x 29.7cm
 * - `A5`: 5.8268in x 8.2677in / 14.8cm x 21cm
 * - `A6`: 4.1339in x 5.8268in / 10.5cm x 14.8cm
 */
export type PaperFormat =
  | "letter"
  | "Letter"
  | "LETTER"
  | "legal"
  | "Legal"
  | "LEGAL"
  | "tabloid"
  | "Tabloid"
  | "TABLOID"
  | "ledger"
  | "Ledger"
  | "LEDGER"
  | "a0"
  | "A0"
  | "a1"
  | "A1"
  | "a2"
  | "A2"
  | "a3"
  | "A3"
  | "a4"
  | "A4"
  | "a5"
  | "A5"
  | "a6"
  | "A6";

/**
 * Margin configuration for PDF generation.
 *
 * Each value can be a number (interpreted as CSS pixels) or a string with a
 * CSS length unit (`px`, `in`, `cm`, `mm`, `pt`, `pc`).
 */
export interface PDFMargin {
  /** Top margin. */
  top?: string | number;
  /** Bottom margin. */
  bottom?: string | number;
  /** Left margin. */
  left?: string | number;
  /** Right margin. */
  right?: string | number;
}

/**
 * Security and resource-limit policy governing network and filesystem asset
 * fetches performed during `Page.goto()`, `Page.addStyleTag()`, and
 * `Page.pdf()`.
 */
export interface AssetSecurityOptions {
  /**
   * Allow outbound HTTP(S) network fetches for remote stylesheets, images,
   * fonts, and `Page.goto("http(s)://...")`.
   *
   * @defaultValue `true`
   */
  allowNetwork?: boolean;

  /**
   * Allow reading local `file://` subresources. When omitted (`undefined`),
   * `file://` subresources are permitted only for same-directory assets of a
   * page navigated via `Page.goto("file://...")`. Pass `true` to allow
   * `file://` access explicitly, or `false` to disable all `file://` reads.
   *
   * @defaultValue `false`
   */
  allowFileAccess?: boolean;

  /**
   * Block requests targeting loopback, RFC 1918 private networks, link-local
   * ranges, cloud metadata endpoints (`169.254.169.254`, `fd00:ec2::254`,
   * `metadata.google.internal`), `.local`, and `.internal` hostnames.
   *
   * @defaultValue `true`
   */
  blockPrivateIPs?: boolean;

  /**
   * Optional explicit hostname allowlist (case-insensitive, e.g.
   * `["127.0.0.1"]` or `["assets.example.com"]`). Overrides `blockPrivateIPs`
   * for explicitly listed hosts and restricts fetches to listed hosts.
   */
  allowedHosts?: readonly string[];

  /**
   * Maximum number of HTTP redirects to follow per request.
   *
   * @defaultValue `3`
   */
  maxRedirects?: number;

  /**
   * Maximum response body size in bytes for a single fetched asset.
   *
   * @defaultValue `10485760` (10 MiB)
   */
  maxAssetBytes?: number;

  /**
   * Maximum cumulative bytes fetched across all subresources in a single render.
   *
   * @defaultValue `26214400` (25 MiB)
   */
  maxTotalAssetBytes?: number;

  /**
   * Maximum number of external subresources (stylesheets, images, fonts)
   * fetched during a single render.
   *
   * @defaultValue `50`
   */
  maxAssets?: number;

  /**
   * Maximum number of concurrent subresource fetches.
   *
   * @defaultValue `6`
   */
  maxConcurrency?: number;
}

/**
 * Alias for {@link AssetSecurityOptions}.
 */
export type NetworkPolicy = AssetSecurityOptions;

/**
 * Extended PDF document metadata and PDF/A / PDF/UA conformance options.
 */
export interface PDFMetadata {
  /** Document title (overrides HTML `<title>` when specified). */
  title?: string;
  /** Document author. */
  author?: string;
  /** Document subject or description. */
  subject?: string;
  /** Comma- or space-separated document keywords. */
  keywords?: string;
  /** Creator application name (defaults to `"@pdfs/lambda-pdf"`). */
  creator?: string;
  /**
   * Enables PDF/A archival conformance (`true` or `"2b"` for PDF/A-2b; `"3b"`
   * for PDF/A-3b with embedded file associated-file extension schemas such as
   * Factur-X / ZUGFeRD).
   *
   * @defaultValue `false`
   */
  pdfa?: boolean | "2b" | "3b";
  /**
   * When `true`, enables PDF/UA-1 accessibility conformance (`pdfuaid:part = 1`
   * XMP identifier, `/ViewerPreferences << /DisplayDocTitle true >>`, `/Tabs /S`
   * on every page, tagged structure tree, and guaranteed non-empty `dc:title`).
   *
   * @defaultValue `false`
   */
  pdfua?: boolean;
}

/**
 * Associated file relationship (`/AFRelationship`) for PDF/A-3 embedded files.
 */
export type PDFAttachmentRelationship =
  | "Data"
  | "Alternative"
  | "Source"
  | "Supplement"
  | "Unspecified";

/**
 * File attachment to embed inside the PDF (`/EmbeddedFiles` + `/AF`), e.g.
 * Factur-X / ZUGFeRD XML invoices for PDF/A-3b hybrid documents.
 */
export interface PDFAttachment {
  /** Filename embedded in the PDF (e.g. `"factur-x.xml"`). */
  name: string;
  /** Raw bytes or UTF-8 text string to embed. */
  data: Uint8Array | string;
  /** MIME type (e.g. `"text/xml"`). Defaults to `"application/octet-stream"`. */
  mimeType?: string;
  /** Optional human-readable description stored in `/Desc`. */
  description?: string;
  /** PDF/A-3 `/AFRelationship` value. Defaults to `"Alternative"`. */
  relationship?: PDFAttachmentRelationship;
}

/**
 * Usage permissions enforced when opening an encrypted PDF with the user password.
 */
export interface PDFEncryptionPermissions {
  /**
   * Printing permission (`false` = disabled, `"lowResolution"` = degraded,
   * `true` or `"highResolution"` = full quality).
   *
   * @defaultValue `"highResolution"`
   */
  printing?: boolean | "lowResolution" | "highResolution";
  /** Allow modifying document contents. @defaultValue `false` */
  modifying?: boolean;
  /** Allow copying text and graphics. @defaultValue `false` */
  copying?: boolean;
  /** Allow adding or modifying annotations and form fields. @defaultValue `false` */
  annotating?: boolean;
}

/**
 * PDF 2.0 AES-256 (R=6) document encryption options.
 *
 * Cannot be combined with `metadata.pdfa` (PDF/A forbids `/Encrypt`).
 */
export interface PDFEncryptionOptions {
  /** Password required to open and view the PDF. */
  userPassword?: string;
  /** Owner password granting full permissions (defaults to `userPassword`). */
  ownerPassword?: string;
  /** Document usage permissions for user-password sessions. */
  permissions?: PDFEncryptionPermissions;
}

/**
 * External PAdES (`/SubFilter /ETSI.CAdES.detached`) signing callback.
 *
 * Receives the 32-byte SHA-256 digest computed over the exact PDF `/ByteRange`
 * slices and returns DER-encoded CMS/PKCS#7 detached signature bytes to embed
 * into `/Contents`.
 */
export type PDFSignCallback = (
  digestSha256: Uint8Array,
) => Uint8Array | Promise<Uint8Array>;

/**
 * Cookie descriptor accepted by {@link Page.setCookie}.
 */
export interface CookieParam {
  /** Cookie name. */
  name: string;
  /** Cookie value. */
  value: string;
  /** Optional request URL from which cookie `domain` and `path` are derived. */
  url?: string;
  /** Optional domain scope (e.g. `"example.com"` or `".example.com"`). */
  domain?: string;
  /** Optional path scope (defaults to `"/"`). */
  path?: string;
  /** Whether the cookie should only be sent over `https:` connections. */
  secure?: boolean;
  /** Accepted for Puppeteer compatibility. */
  httpOnly?: boolean;
  /** Accepted for Puppeteer compatibility. */
  sameSite?: "Strict" | "Lax" | "None";
  /** Optional expiration timestamp in Unix seconds (`-1` or omitted = session). */
  expires?: number;
}

/**
 * Machine-readable warning codes emitted via {@link RenderWarningCallback}.
 *
 * `"missing_glyph"` is emitted at most once per render, after rendering, when
 * the page contains characters that none of the fonts used for them can draw.
 * Its message lists the code points (`U+2713`) by `font-family`. With
 * `metadata.pdfa` those characters are drawn as a replacement character and
 * the original text is kept in `/ActualText`.
 *
 * `"table_overflow"` is emitted at most once per render, after rendering, when
 * a table on a printed page is wider than the space it has, so that its last
 * columns are cut off. Its message has the page, the widths, and what to change.
 */
export type RenderWarningCode =
  | "asset_blocked"
  | "asset_fetch_failed"
  | "asset_budget_exceeded"
  | "javascript_unsupported"
  | "missing_glyph"
  | "table_overflow";

/**
 * Structured non-fatal diagnostic emitted during asset fetching, page
 * configuration, or rendering (for example, blocked SSRF URLs, failed remote
 * fetches, calling `page.setJavaScriptEnabled(true)`, characters missing from
 * every font, or a table wider than the page).
 */
export interface RenderWarning {
  /** Machine-readable warning category. */
  code: RenderWarningCode;
  /** Human-readable description of the warning. */
  message: string;
  /** Optional asset kind when the warning relates to a subresource. */
  kind?: "stylesheet" | "image" | "font" | "navigation";
  /** Optional URL associated with the warning. */
  url?: string;
}

/**
 * Optional callback invoked whenever a non-fatal render warning occurs.
 */
export type RenderWarningCallback = (warning: RenderWarning) => void;

/**
 * Valid options to configure PDF generation via `Page.pdf()`.
 */
export interface PDFOptions {
  /**
   * Scales the rendering of the web page. Amount must be between `0.1` and `2`.
   *
   * @defaultValue `1`
   */
  scale?: number;

  /**
   * Whether to show the header and footer.
   *
   * @defaultValue `false`
   */
  displayHeaderFooter?: boolean;

  /**
   * HTML template for the print header. Should be valid HTML with the
   * following classes used to inject values into them:
   * - `date`: formatted print date
   * - `title`: document title
   * - `url`: document location
   * - `pageNumber`: current page number
   * - `totalPages`: total pages in the document
   */
  headerTemplate?: string;

  /**
   * HTML template for the print footer. Has the same constraints and support
   * for special classes as {@link PDFOptions.headerTemplate}.
   */
  footerTemplate?: string;

  /**
   * Set to `true` to print background graphics.
   *
   * @defaultValue `false`
   */
  printBackground?: boolean;

  /**
   * Whether to print in landscape orientation.
   *
   * @defaultValue `false`
   */
  landscape?: boolean;

  /**
   * Paper ranges to print, e.g. `1-5, 8, 11-13`.
   *
   * @defaultValue The empty string, which means all pages are printed.
   */
  pageRanges?: string;

  /**
   * Paper format.
   *
   * @remarks
   * If set, this takes priority over the `width` and `height` options.
   *
   * @defaultValue `'letter'`
   */
  format?: PaperFormat;

  /**
   * Sets the width of paper. You can pass in a number or a string with a unit.
   */
  width?: string | number;

  /**
   * Sets the height of paper. You can pass in a number or a string with a unit.
   */
  height?: string | number;

  /**
   * Give any CSS `@page` size declared in the page priority over what is
   * declared in the `width`, `height`, or `format` option.
   *
   * @defaultValue `false`, which will scale the content to fit the paper size.
   */
  preferCSSPageSize?: boolean;

  /**
   * Set the PDF margins.
   *
   * @defaultValue `undefined` (no margins are set).
   */
  margin?: PDFMargin;

  /**
   * The path to save the file to.
   *
   * @remarks
   * If the path is relative, it's resolved relative to the current working
   * directory.
   *
   * @defaultValue `undefined`, which means the PDF will not be written to disk.
   */
  path?: string;

  /**
   * Hides default white background and allows generating PDFs with
   * transparency.
   *
   * @defaultValue `false`
   */
  omitBackground?: boolean;

  /**
   * Generate tagged (accessible) PDF.
   *
   * @experimental
   * @defaultValue `true`
   */
  tagged?: boolean;

  /**
   * Generate document outline.
   *
   * @experimental
   * @defaultValue `false`
   */
  outline?: boolean;

  /**
   * Timeout in milliseconds. Pass `0` to disable timeout.
   *
   * @defaultValue `30_000`
   */
  timeout?: number;

  /**
   * If `true`, waits for fonts to be ready before rendering.
   *
   * @defaultValue `true`
   */
  waitForFonts?: boolean;

  /**
   * Extended PDF document metadata (title, author, subject, keywords, creator)
   * and optional PDF/A-2b conformance flag.
   */
  metadata?: PDFMetadata;

  /**
   * Optional JPEG encoding quality (`1`–`101`) passed to Skia's PDF backend
   * (`encodingQuality`). For example, `85` encodes decoded WebP/PNG/JPEG photos
   * as compact JPEG streams instead of lossless `/FlateDecode`. Omit for
   * lossless default (`101`).
   */
  imageQuality?: number;

  /**
   * Optional maximum effective image resolution in DPI (e.g. `150` or `100`).
   * Oversized raster photos whose intrinsic dimensions exceed
   * `targetBoxInches * maxImageDpi * 1.25` are downsampled onto an offscreen
   * raster before embedding in the PDF.
   */
  maxImageDpi?: number;

  /**
   * Largest size in bytes the engine's WebAssembly memory may reach during this
   * render, such as `96 * 1024 * 1024`. A document that needs more rejects with a
   * `PDFMemoryLimitError` instead of making the platform stop the process.
   *
   * Leave room for what is outside that memory: the runtime itself, the HTML
   * string, and the copy of the PDF that is returned. An idle engine takes 8 MiB.
   * Ignored by a renderer set with `registerNativeRenderer()`.
   *
   * @defaultValue `undefined` (up to 2 GiB, as far as the platform allows).
   */
  maxMemoryBytes?: number;

  /**
   * Optional security and resource-limit policy for external asset fetches
   * during PDF rendering.
   */
  security?: AssetSecurityOptions;

  /**
   * Optional file attachments to embed in the PDF (`/EmbeddedFiles` + `/AF`),
   * such as `factur-x.xml` / ZUGFeRD XML invoices in PDF/A-3b documents.
   */
  attachments?: PDFAttachment[];

  /**
   * Optional PDF 2.0 AES-256 (R=6) document encryption configuration.
   *
   * Throws a `RangeError` if combined with `metadata.pdfa`.
   */
  encryption?: PDFEncryptionOptions;

  /**
   * Optional external PAdES (`/ByteRange`) signing hook. Receives the 32-byte
   * SHA-256 digest of the PDF byte ranges and embeds the returned CMS/PKCS#7
   * signature bytes into `/Contents` without shifting byte offsets.
   */
  sign?: PDFSignCallback;

  /**
   * Optional diagnostic callback invoked whenever a non-fatal render warning
   * occurs (such as a failed remote asset fetch, a URL blocked by
   * {@link AssetSecurityOptions}, characters missing from every font, or a table
   * wider than the page). Overrides `LaunchOptions.onWarning` for this render
   * call when provided.
   */
  onWarning?: RenderWarningCallback;
}

/**
 * Compatibility alias for {@link PDFOptions}.
 *
 * @deprecated Use {@link PDFOptions} instead.
 */
export type PdfOptions = PDFOptions;

/**
 * Lifecycle events accepted by navigation and content-setting wait options.
 */
export type PuppeteerLifeCycleEvent =
  | "load"
  | "domcontentloaded"
  | "networkidle0"
  | "networkidle2";

/**
 * Options for waiting on page lifecycle events.
 */
export interface WaitForOptions {
  /**
   * Maximum wait time in milliseconds. Pass `0` to disable the timeout.
   *
   * @defaultValue `30000`
   */
  timeout?: number;

  /**
   * When to consider waiting succeeds. Given an array of event strings,
   * waiting is considered to be successful after all events have been fired.
   *
   * @defaultValue `'load'`
   */
  waitUntil?: PuppeteerLifeCycleEvent | PuppeteerLifeCycleEvent[];

  /**
   * A signal object that allows you to cancel the call.
   */
  signal?: AbortSignal;
}

/**
 * Options for navigating to a URL via `Page.goto()`.
 */
export interface GoToOptions extends WaitForOptions {
  /**
   * Referer header value. If provided it will take preference over the referer
   * header value set by `Page.setExtraHTTPHeaders()`.
   */
  referer?: string;

  /**
   * Referrer policy header value.
   */
  referrerPolicy?: string;

  /**
   * Optional security and resource-limit policy overriding the page default
   * for this navigation.
   */
  security?: AssetSecurityOptions;
}

/**
 * Options for injecting a `<style>` or `<link rel="stylesheet">` tag via
 * `Page.addStyleTag()`.
 */
export interface FrameAddStyleTagOptions {
  /**
   * The URL of the CSS file to be added.
   */
  url?: string;

  /**
   * The path to a CSS file to be injected into the frame.
   *
   * @remarks
   * If `path` is a relative path, it is resolved relative to the current
   * working directory.
   */
  path?: string;

  /**
   * Raw CSS content to be injected into the frame.
   */
  content?: string;

  /**
   * Optional security and resource-limit policy overriding the page default
   * when fetching a stylesheet via `url`.
   */
  security?: AssetSecurityOptions;
}

/**
 * Viewport dimensions and device characteristics for a page.
 */
export interface Viewport {
  /**
   * The page width in CSS pixels.
   *
   * @remarks
   * Setting this value to `0` will reset this value to the system default.
   */
  width: number;

  /**
   * The page height in CSS pixels.
   *
   * @remarks
   * Setting this value to `0` will reset this value to the system default.
   */
  height: number;

  /**
   * Specify device scale factor.
   *
   * @remarks
   * Setting this value to `0` will reset this value to the system default.
   *
   * @defaultValue `1`
   */
  deviceScaleFactor?: number;

  /**
   * Whether the `meta viewport` tag is taken into account.
   *
   * @defaultValue `false`
   */
  isMobile?: boolean;

  /**
   * Specify if the viewport supports touch events.
   *
   * @defaultValue `false`
   */
  hasTouch?: boolean;

  /**
   * Specifies if the viewport is in landscape mode.
   *
   * @defaultValue `false`
   */
  isLandscape?: boolean;
}

/**
 * A CSS media feature to emulate.
 */
export interface MediaFeature {
  /**
   * A name of the feature, for example, `'prefers-reduced-motion'`.
   */
  name: string;

  /**
   * A value for the feature, for example, `'reduce'`.
   */
  value: string;
}

/**
 * Puppeteer-compatible browser launch options.
 *
 * Additional browser-specific properties (such as `args`, `executablePath`,
 * etc.) are accepted via the index signature so existing Puppeteer launch
 * calls type-check seamlessly.
 */
export interface LaunchOptions {
  /**
   * Whether to run in headless mode.
   */
  headless?: boolean | "shell";

  /**
   * Maximum time in milliseconds to wait for the browser instance to start.
   */
  timeout?: number;

  /**
   * Sets the viewport for each page. Pass `null` to disable default viewport.
   */
  defaultViewport?: Viewport | null;

  /**
   * Default security and resource-limit policy inherited by every {@link Page}
   * created by this browser.
   */
  security?: AssetSecurityOptions;

  /**
   * Default diagnostic callback inherited by every {@link Page} created by
   * this browser for non-fatal warnings (failed or blocked asset fetches,
   * `page.setJavaScriptEnabled(true)`, etc.).
   */
  onWarning?: RenderWarningCallback;

  /**
   * Additional Puppeteer launch options accepted for drop-in compatibility.
   */
  [key: string]: unknown;
}

/**
 * Input descriptor for registering an additional custom font with the renderer.
 */
export interface CustomFontInput {
  /**
   * CSS font-family name under which this font face will be registered.
   */
  family: string;

  /**
   * Raw font file bytes (TTF/OTF/WOFF).
   */
  data: Uint8Array;

  /**
   * Numeric CSS font-weight (e.g. `400` for normal, `700` for bold), or the
   * minimum weight of a variable font range.
   *
   * @defaultValue `400`
   */
  weight?: number;

  /**
   * Optional upper bound of a CSS variable font weight range (e.g. `900` for
   * `font-weight: 100 900`). Defaults to `weight` when omitted.
   */
  weightMax?: number;

  /**
   * Whether this font face is italic.
   *
   * @defaultValue `false`
   */
  italic?: boolean;

  /**
   * Optional inclusive Unicode codepoint ranges `[start, end]` matching CSS
   * `@font-face` `unicode-range`. When omitted or empty, all codepoints match.
   */
  unicodeRanges?: [number, number][];
}

/**
 * Serialized custom font entry passed across the Wasm ABI.
 */
export interface NormalizedCustomFont {
  /** CSS font-family name. */
  family: string;
  /** Numeric CSS font-weight (or minimum weight for variable fonts). */
  weight: number;
  /** Optional maximum weight for variable font ranges (`font-weight: 100 900`). */
  weightMax?: number;
  /** Whether the face is italic. */
  italic: boolean;
  /** Base64-encoded font bytes. */
  base64: string;
  /** Optional inclusive Unicode codepoint ranges `[start, end]`. */
  unicodeRanges?: [number, number][];
}

/**
 * Serialized file attachment passed across the Wasm ABI.
 */
export interface NormalizedPDFAttachment {
  /** Embedded filename. */
  name: string;
  /** Base64-encoded file bytes. */
  base64: string;
  /** MIME type string. */
  mimeType: string;
  /** Optional description string. */
  description?: string;
  /** Associated file relationship (`/AFRelationship`). */
  relationship: PDFAttachmentRelationship;
}

/**
 * Serialized AES-256 R=6 encryption configuration passed across the Wasm ABI.
 */
export interface NormalizedPDFEncryption {
  /** User password. */
  userPassword: string;
  /** Owner password. */
  ownerPassword: string;
  /** Printing permission level. */
  printing: "none" | "low" | "high";
  /** Allow modifying document contents. */
  modifying: boolean;
  /** Allow copying text/graphics. */
  copying: boolean;
  /** Allow annotations/forms. */
  annotating: boolean;
  /** Optional 64-byte CSPRNG seed encoded as hex. */
  randomSeedHex?: string;
}

/**
 * Internal JSON-serializable render request payload passed across the Wasm ABI.
 */
export interface NormalizedRenderRequest {
  /** Raw HTML document string to render. */
  html: string;
  /** Resolved paper width in 96-DPI CSS pixels (after `landscape` swap). */
  widthPx: number;
  /** Resolved paper height in 96-DPI CSS pixels (after `landscape` swap). */
  heightPx: number;
  /** Page render scale factor in `[0.1, 2.0]`. */
  scale: number;
  /** Top page margin in 96-DPI CSS pixels. */
  marginTopPx: number;
  /** Right page margin in 96-DPI CSS pixels. */
  marginRightPx: number;
  /** Bottom page margin in 96-DPI CSS pixels. */
  marginBottomPx: number;
  /** Left page margin in 96-DPI CSS pixels. */
  marginLeftPx: number;
  /** Whether to paint CSS background colors and images. */
  printBackground: boolean;
  /** Whether to omit the default white page background. */
  omitBackground: boolean;
  /** Whether CSS `@page` size rules take priority over paper options. */
  preferCssPageSize: boolean;
  /** Whether landscape orientation was requested. */
  landscape: boolean;
  /** True if the caller explicitly specified `format`, `width`, or `height`. */
  hasExplicitSize: boolean;
  /** Raw page ranges specification string (empty string means all pages). */
  pageRanges: string;
  /** Whether to render header and footer templates. */
  displayHeaderFooter: boolean;
  /** HTML template for the page header. */
  headerTemplate: string;
  /** HTML template for the page footer. */
  footerTemplate: string;
  /** Whether to emit tagged (accessible) PDF structure. */
  tagged: boolean;
  /** Whether to emit a PDF document outline (bookmarks). */
  outline: boolean;
  /** Emulated CSS media type. */
  mediaType: "print" | "screen";
  /** Emulated CSS media features. */
  mediaFeatures: MediaFeature[];
  /** Emulated viewport width in CSS pixels. */
  viewportWidthPx: number;
  /** Emulated viewport height in CSS pixels. */
  viewportHeightPx: number;
  /** Document URL used for header/footer `.url` injection and relative refs. */
  url: string;
  /** Formatted date string used for header/footer `.date` injection. */
  dateStr: string;
  /** Additional CSS stylesheets injected via `addStyleTag()`. */
  extraCss: string[];
  /** Map of image URL to base64-encoded image bytes pre-fetched in TS. */
  images: Record<string, string>;
  /** Custom font faces encoded as base64 for registration in Wasm. */
  customFonts: NormalizedCustomFont[];
  /** Optional extended PDF metadata and PDF/A conformance settings. */
  metadata?: PDFMetadata;
  /** Optional JPEG encoding quality (`1`–`101`) for raster images in PDF output. */
  imageQuality?: number;
  /** Optional maximum image DPI for downsampling oversized raster photos. */
  maxImageDpi?: number;
  /** Optional embedded file attachments (`/EmbeddedFiles` + `/AF`). */
  attachments?: NormalizedPDFAttachment[];
  /** Optional PDF 2.0 AES-256 R=6 encryption parameters. */
  encryption?: NormalizedPDFEncryption;
  /** Reserve a PAdES `/ByteRange` signature placeholder for external signing. */
  reserveSignature?: boolean;
  /** Size in bytes to reserve inside `/Contents <...>` (default 8192). */
  signatureContentsBytes?: number;
}
