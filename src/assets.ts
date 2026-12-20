/**
 * Pure TypeScript asset pre-processor that fetches external stylesheets,
 * images, and `@font-face` fonts before invoking the I/O-free Rust Wasm engine.
 *
 * @module
 */

import {
  bytesToBase64,
  DEFAULT_MAX_ASSET_BYTES,
  DEFAULT_MAX_ASSETS,
  DEFAULT_MAX_CONCURRENCY,
  DEFAULT_MAX_TOTAL_ASSET_BYTES,
  fetchBytes,
  readFileBytes,
  validateAssetUrl,
} from "./io.ts";
import type { AssetSecurityOptions, NormalizedCustomFont } from "./types.ts";

const utf8Decoder = new TextDecoder("utf-8", { fatal: false });

/**
 * External assets collected prior to Wasm PDF rendering.
 */
export interface CollectedAssets {
  /** Map of image source references to base64-encoded image bytes. */
  images: Record<string, string>;
  /** CSS text fetched from external `<link rel="stylesheet">` elements. */
  extraCss: string[];
  /** Custom font faces fetched from external `@font-face` declarations. */
  customFonts: NormalizedCustomFont[];
}

interface FontFaceSpec {
  family: string;
  weight: number;
  italic: boolean;
  resolvedUrl: string;
}

const LINK_TAG_RE = /<link\b[^>]*>/gi;
const IMG_TAG_RE = /<img\b[^>]*>/gi;
const STYLE_TAG_RE = /<style\b[^>]*>([\s\S]*?)<\/style>/gi;
const ATTR_RE =
  /([a-zA-Z_:][-a-zA-Z0-9_:.]*)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'=<>`]+))/g;
const FONT_FACE_RE = /@font-face\s*\{([^}]*)\}/gi;
const CSS_URL_RE = /url\(\s*(?:"([^"]+)"|'([^']+)'|([^)"'\s]+))\s*\)/gi;

function decodeHtmlEntities(value: string): string {
  return value
    .replace(/&amp;/gi, "&")
    .replace(/&lt;/gi, "<")
    .replace(/&gt;/gi, ">")
    .replace(/&quot;/gi, '"')
    .replace(/&#39;/gi, "'")
    .replace(/&#x27;/gi, "'");
}

function parseTagAttributes(tag: string): Record<string, string> {
  const attrs: Record<string, string> = {};
  ATTR_RE.lastIndex = 0;
  let match: RegExpExecArray | null;
  while ((match = ATTR_RE.exec(tag)) !== null) {
    const name = match[1].toLowerCase();
    const rawVal = match[2] ?? match[3] ?? match[4] ?? "";
    attrs[name] = decodeHtmlEntities(rawVal.trim());
  }
  return attrs;
}

function isHttpUrl(url: string): boolean {
  return url.startsWith("http://") || url.startsWith("https://");
}

function isRemoteOrFileUrl(url: string): boolean {
  return isHttpUrl(url) || url.startsWith("file://");
}

function canonicalizeFilePath(pathname: string): string | null {
  let decoded: string;
  try {
    decoded = decodeURIComponent(pathname);
  } catch {
    return null;
  }
  if (decoded.includes("\0") || decoded.includes("\\")) {
    return null;
  }
  let prefix = "/";
  let rest = decoded;
  if (/^\/[A-Za-z]:\//.test(decoded)) {
    prefix = `${decoded.slice(1, 3).toLowerCase()}/`;
    rest = decoded.slice(3);
  } else if (decoded.startsWith("/")) {
    rest = decoded.slice(1);
  }
  const stack: string[] = [];
  for (const seg of rest.split("/")) {
    if (seg === "" || seg === ".") continue;
    if (seg === "..") {
      if (stack.length > 0) stack.pop();
      continue;
    }
    stack.push(seg);
  }
  return `${prefix}${stack.join("/")}`;
}

function isFileUrlConfinedToBase(targetUrl: string, baseUrl: string): boolean {
  try {
    const targetParsed = new URL(targetUrl);
    const baseParsed = new URL(baseUrl);
    if (targetParsed.protocol !== "file:" || baseParsed.protocol !== "file:") {
      return false;
    }
    if (
      targetParsed.hostname.toLowerCase() !== baseParsed.hostname.toLowerCase()
    ) {
      return false;
    }
    const targetPath = canonicalizeFilePath(targetParsed.pathname);
    const baseDirUrl = new URL("./", baseParsed);
    const baseDirPath = canonicalizeFilePath(baseDirUrl.pathname);
    if (targetPath === null || baseDirPath === null) {
      return false;
    }
    const normalizedDir = baseDirPath.endsWith("/")
      ? baseDirPath
      : `${baseDirPath}/`;
    return targetPath.startsWith(normalizedDir);
  } catch {
    return false;
  }
}

function isPermittedResolvedUrl(
  resolved: string,
  confinementBaseUrl: string,
  security?: AssetSecurityOptions,
): boolean {
  if (resolved.startsWith("file://")) {
    if (security?.allowFileAccess === false) {
      return false;
    }
    if (security?.allowFileAccess === true) {
      return validateAssetUrl(resolved, security);
    }
    // Default (`allowFileAccess` omitted): only permit same-directory assets of
    // a page loaded via `page.goto("file://...")`.
    return confinementBaseUrl.startsWith("file://") &&
      isFileUrlConfinedToBase(resolved, confinementBaseUrl);
  }
  return validateAssetUrl(resolved, security);
}

function resolveAssetUrl(
  rawRef: string,
  baseUrl: string,
  confinementBaseUrl: string,
  security?: AssetSecurityOptions,
): string | null {
  const trimmed = rawRef.trim();
  if (
    trimmed === "" ||
    trimmed.startsWith("data:") ||
    trimmed.startsWith("blob:") ||
    trimmed.startsWith("#") ||
    trimmed.startsWith("javascript:")
  ) {
    return null;
  }

  let resolved: string;
  if (isHttpUrl(trimmed) || trimmed.startsWith("file://")) {
    try {
      resolved = new URL(trimmed).href;
    } catch {
      return null;
    }
  } else {
    if (!isRemoteOrFileUrl(baseUrl)) {
      return null;
    }
    try {
      resolved = new URL(trimmed, baseUrl).href;
    } catch {
      return null;
    }
  }

  if (!isRemoteOrFileUrl(resolved)) {
    return null;
  }

  return isPermittedResolvedUrl(resolved, confinementBaseUrl, security)
    ? resolved
    : null;
}

function fileUrlToPath(fileUrl: string): string {
  const url = new URL(fileUrl);
  let pathname = decodeURIComponent(url.pathname);
  // Handle Windows drive paths such as file:///C:/path/to/file
  if (/^\/[A-Za-z]:\//.test(pathname)) {
    pathname = pathname.slice(1);
  }
  return pathname;
}

interface FetchBudget {
  readonly maxAssetBytes: number;
  readonly maxTotalAssetBytes: number;
  usedBytes: number;
}

async function loadBinaryResource(
  url: string,
  budget: FetchBudget,
  signal?: AbortSignal,
  security?: AssetSecurityOptions,
): Promise<Uint8Array> {
  const remaining = budget.maxTotalAssetBytes - budget.usedBytes;
  if (remaining <= 0) {
    throw new Error(
      `Total asset byte budget (${budget.maxTotalAssetBytes} bytes) exhausted before fetching "${url}".`,
    );
  }
  const perAssetCap = Math.min(budget.maxAssetBytes, remaining);

  let bytes: Uint8Array;
  if (url.startsWith("file://")) {
    bytes = await readFileBytes(fileUrlToPath(url));
    if (bytes.byteLength > perAssetCap) {
      throw new Error(
        `Local asset "${url}" exceeds maximum allowed size (${perAssetCap} bytes).`,
      );
    }
  } else {
    bytes = await fetchBytes(url, signal, {
      ...security,
      maxAssetBytes: perAssetCap,
    });
  }

  if (budget.usedBytes + bytes.byteLength > budget.maxTotalAssetBytes) {
    throw new Error(
      `Total asset byte budget (${budget.maxTotalAssetBytes} bytes) exceeded while loading "${url}".`,
    );
  }
  budget.usedBytes += bytes.byteLength;
  return bytes;
}

async function loadTextResource(
  url: string,
  budget: FetchBudget,
  signal?: AbortSignal,
  security?: AssetSecurityOptions,
): Promise<string> {
  const bytes = await loadBinaryResource(url, budget, signal, security);
  return utf8Decoder.decode(bytes);
}

async function runWithConcurrency<T, R>(
  items: readonly T[],
  limit: number,
  worker: (item: T) => Promise<R>,
): Promise<PromiseSettledResult<R>[]> {
  if (items.length === 0) {
    return [];
  }
  const results = new Array<PromiseSettledResult<R>>(items.length);
  const poolSize = Math.max(1, Math.min(limit, items.length));
  let nextIdx = 0;

  const runWorker = async (): Promise<void> => {
    while (true) {
      const idx = nextIdx++;
      if (idx >= items.length) {
        return;
      }
      try {
        const value = await worker(items[idx]);
        results[idx] = { status: "fulfilled", value };
      } catch (reason) {
        results[idx] = { status: "rejected", reason };
      }
    }
  };

  await Promise.all(Array.from({ length: poolSize }, () => runWorker()));
  return results;
}

function parseFontWeight(raw: string | undefined): number {
  if (!raw) {
    return 400;
  }
  const firstToken = raw.trim().split(/\s+/)[0]?.toLowerCase() ?? "";
  if (firstToken === "bold") {
    return 700;
  }
  if (firstToken === "normal") {
    return 400;
  }
  const parsed = Number.parseInt(firstToken, 10);
  if (Number.isFinite(parsed) && parsed >= 1 && parsed <= 1000) {
    return parsed;
  }
  return 400;
}

function extractCssDeclaration(block: string, propName: string): string | null {
  const target = propName.toLowerCase();
  let start = 0;
  let inSingle = false;
  let inDouble = false;
  let parenDepth = 0;
  for (let i = 0; i <= block.length; i++) {
    const ch = i < block.length ? block[i] : ";";
    if (ch === "'" && !inDouble) {
      inSingle = !inSingle;
      continue;
    }
    if (ch === '"' && !inSingle) {
      inDouble = !inDouble;
      continue;
    }
    if (!inSingle && !inDouble) {
      if (ch === "(") parenDepth++;
      else if (ch === ")" && parenDepth > 0) parenDepth--;
    }
    if (ch === ";" && !inSingle && !inDouble && parenDepth === 0) {
      const decl = block.slice(start, i).trim();
      start = i + 1;
      const colonIdx = decl.indexOf(":");
      if (colonIdx > 0) {
        const name = decl.slice(0, colonIdx).trim().toLowerCase();
        if (name === target) {
          return decl.slice(colonIdx + 1).trim();
        }
      }
    }
  }
  return null;
}

function stripCssQuotes(value: string): string {
  const trimmed = value.trim();
  if (
    (trimmed.startsWith('"') && trimmed.endsWith('"')) ||
    (trimmed.startsWith("'") && trimmed.endsWith("'"))
  ) {
    return trimmed.slice(1, -1).trim();
  }
  return trimmed;
}

function extractFontFaceSpecs(
  css: string,
  cssBaseUrl: string,
  confinementBaseUrl: string,
  security?: AssetSecurityOptions,
): FontFaceSpec[] {
  const specs: FontFaceSpec[] = [];
  FONT_FACE_RE.lastIndex = 0;
  let blockMatch: RegExpExecArray | null;

  while ((blockMatch = FONT_FACE_RE.exec(css)) !== null) {
    const body = blockMatch[1];
    const familyRaw = extractCssDeclaration(body, "font-family");
    const srcRaw = extractCssDeclaration(body, "src");
    if (!familyRaw || !srcRaw) {
      continue;
    }

    const family = stripCssQuotes(familyRaw);
    if (family === "") {
      continue;
    }

    const weightRaw = extractCssDeclaration(body, "font-weight") ?? undefined;
    const styleRaw = extractCssDeclaration(body, "font-style")?.toLowerCase() ??
      "";
    const weight = parseFontWeight(weightRaw);
    const italic = styleRaw.includes("italic") || styleRaw.includes("oblique");

    const candidateUrls: string[] = [];
    let inlineDataBase64: string | null = null;
    CSS_URL_RE.lastIndex = 0;
    let urlMatch: RegExpExecArray | null;
    while ((urlMatch = CSS_URL_RE.exec(srcRaw)) !== null) {
      const rawUrl = (urlMatch[1] ?? urlMatch[2] ?? urlMatch[3] ?? "").trim();
      if (/^data:[^,]*;base64,/i.test(rawUrl)) {
        const commaIdx = rawUrl.indexOf(",");
        if (commaIdx !== -1 && inlineDataBase64 === null) {
          inlineDataBase64 = rawUrl.slice(commaIdx + 1).trim();
        }
        continue;
      }
      const resolved = resolveAssetUrl(
        rawUrl,
        cssBaseUrl,
        confinementBaseUrl,
        security,
      );
      if (resolved !== null) {
        candidateUrls.push(resolved);
      }
    }

    if (candidateUrls.length === 0 && inlineDataBase64 === null) {
      continue;
    }

    // Prefer TTF/OTF/WOFF2/WOFF (all natively supported in Rust/Skia via wuff).
    const preferred = candidateUrls.length > 0
      ? (candidateUrls.find((u) =>
        /\.(ttf|otf|woff2|woff)(?:[?#]|$)/i.test(u)
      ) ?? candidateUrls[0])
      : `data:inline;base64,${inlineDataBase64}`;

    specs.push({
      family,
      weight,
      italic,
      resolvedUrl: preferred,
    });
  }

  return specs;
}

function extractInlineStyleBlocks(html: string): string[] {
  const blocks: string[] = [];
  STYLE_TAG_RE.lastIndex = 0;
  let match: RegExpExecArray | null;
  while ((match = STYLE_TAG_RE.exec(html)) !== null) {
    if (match[1].trim().length > 0) {
      blocks.push(match[1]);
    }
  }
  return blocks;
}

function throwIfAborted(signal?: AbortSignal): void {
  if (signal?.aborted) {
    throw signal.reason instanceof Error
      ? signal.reason
      : new DOMException("The operation was aborted.", "AbortError");
  }
}

/**
 * Collects and pre-fetches external stylesheets, images, and `@font-face`
 * fonts referenced by the HTML document and injected CSS.
 *
 * - Skips `data:` URIs (decoded natively by the Rust engine).
 * - Deduplicates network/filesystem fetches and runs them concurrently.
 * - Fails gracefully when optional remote assets cannot be reached.
 *
 * @param html - Raw HTML document string.
 * @param extraCss - Additional CSS strings injected via `Page.addStyleTag()`.
 * @param baseUrl - Base URL used to resolve relative asset references.
 * @param waitForFonts - When `false`, skips fetching external `@font-face` fonts.
 * @param signal - Optional abort signal for timeout/cancellation.
 * @param security - Optional security & resource-limit policy.
 */
export async function collectRemoteAssets(
  html: string,
  extraCss: string[],
  baseUrl: string,
  waitForFonts: boolean,
  signal?: AbortSignal,
  security?: AssetSecurityOptions,
): Promise<CollectedAssets> {
  throwIfAborted(signal);

  const maxAssets = Math.max(
    0,
    Math.floor(security?.maxAssets ?? DEFAULT_MAX_ASSETS),
  );
  const maxConcurrency = Math.max(
    1,
    Math.floor(security?.maxConcurrency ?? DEFAULT_MAX_CONCURRENCY),
  );
  const budget: FetchBudget = {
    maxAssetBytes: Math.max(
      0,
      Math.floor(security?.maxAssetBytes ?? DEFAULT_MAX_ASSET_BYTES),
    ),
    maxTotalAssetBytes: Math.max(
      0,
      Math.floor(security?.maxTotalAssetBytes ?? DEFAULT_MAX_TOTAL_ASSET_BYTES),
    ),
    usedBytes: 0,
  };
  let scheduledAssets = 0;

  // 1. Discover external <link rel="stylesheet" href="..."> URLs (preserve order, deduplicate).
  const stylesheetUrls: string[] = [];
  const seenStylesheets = new Set<string>();
  LINK_TAG_RE.lastIndex = 0;
  let linkMatch: RegExpExecArray | null;
  while (
    scheduledAssets < maxAssets && (linkMatch = LINK_TAG_RE.exec(html)) !== null
  ) {
    const attrs = parseTagAttributes(linkMatch[0]);
    const relTokens = (attrs.rel ?? "").toLowerCase().split(/\s+/);
    if (!relTokens.includes("stylesheet") || !attrs.href) {
      continue;
    }
    const resolved = resolveAssetUrl(attrs.href, baseUrl, baseUrl, security);
    if (resolved !== null && !seenStylesheets.has(resolved)) {
      seenStylesheets.add(resolved);
      stylesheetUrls.push(resolved);
      scheduledAssets++;
    }
  }

  // 2. Discover external <img src="..."> references (map resolved URL -> original src keys).
  const imageRefsByResolvedUrl = new Map<string, Set<string>>();
  IMG_TAG_RE.lastIndex = 0;
  let imgMatch: RegExpExecArray | null;
  while ((imgMatch = IMG_TAG_RE.exec(html)) !== null) {
    const attrs = parseTagAttributes(imgMatch[0]);
    const rawSrc = attrs.src;
    if (!rawSrc) {
      continue;
    }
    const resolved = resolveAssetUrl(rawSrc, baseUrl, baseUrl, security);
    if (resolved === null) {
      continue;
    }
    let refs = imageRefsByResolvedUrl.get(resolved);
    if (!refs) {
      if (scheduledAssets >= maxAssets) {
        continue;
      }
      refs = new Set<string>();
      imageRefsByResolvedUrl.set(resolved, refs);
      scheduledAssets++;
    }
    refs.add(rawSrc);
  }

  // 3. Fetch stylesheets and images through a bounded concurrency pool.
  type PrimaryTask =
    | { kind: "stylesheet"; url: string }
    | { kind: "image"; url: string };
  const primaryTasks: PrimaryTask[] = [
    ...stylesheetUrls.map((url): PrimaryTask => ({ kind: "stylesheet", url })),
    ...Array.from(imageRefsByResolvedUrl.keys()).map((url): PrimaryTask => ({
      kind: "image",
      url,
    })),
  ];

  const primaryResults = await runWithConcurrency(
    primaryTasks,
    maxConcurrency,
    async (task) => {
      throwIfAborted(signal);
      if (task.kind === "stylesheet") {
        return {
          kind: "stylesheet" as const,
          url: task.url,
          css: await loadTextResource(task.url, budget, signal, security),
        };
      }
      return {
        kind: "image" as const,
        url: task.url,
        base64: bytesToBase64(
          await loadBinaryResource(task.url, budget, signal, security),
        ),
      };
    },
  );

  throwIfAborted(signal);

  const fetchedStylesheets: Array<{ url: string; css: string }> = [];
  const images: Record<string, string> = {};
  for (const res of primaryResults) {
    if (res.status !== "fulfilled") {
      continue;
    }
    if (res.value.kind === "stylesheet") {
      fetchedStylesheets.push({ url: res.value.url, css: res.value.css });
    } else {
      const { url, base64 } = res.value;
      const rawRefs = imageRefsByResolvedUrl.get(url);
      if (rawRefs && rawRefs.size > 0) {
        for (const rawRef of rawRefs) {
          images[rawRef] = base64;
        }
      } else {
        images[url] = base64;
      }
    }
  }

  // 4. Discover and fetch external @font-face fonts if waitForFonts is enabled.
  const customFonts: NormalizedCustomFont[] = [];
  if (waitForFonts !== false) {
    const fontSpecs: FontFaceSpec[] = [];

    for (const inlineCss of extractInlineStyleBlocks(html)) {
      fontSpecs.push(
        ...extractFontFaceSpecs(inlineCss, baseUrl, baseUrl, security),
      );
    }
    for (const css of extraCss) {
      fontSpecs.push(...extractFontFaceSpecs(css, baseUrl, baseUrl, security));
    }
    for (const sheet of fetchedStylesheets) {
      fontSpecs.push(
        ...extractFontFaceSpecs(sheet.css, sheet.url, baseUrl, security),
      );
    }

    if (fontSpecs.length > 0) {
      const fontBytesByUrl = new Map<string, string>();
      const seenRemoteFonts = new Set<string>();
      const remoteFontUrls: string[] = [];
      for (const spec of fontSpecs) {
        if (spec.resolvedUrl.startsWith("data:inline;base64,")) {
          fontBytesByUrl.set(
            spec.resolvedUrl,
            spec.resolvedUrl.slice("data:inline;base64,".length),
          );
        } else if (
          !seenRemoteFonts.has(spec.resolvedUrl) &&
          scheduledAssets < maxAssets
        ) {
          seenRemoteFonts.add(spec.resolvedUrl);
          remoteFontUrls.push(spec.resolvedUrl);
          scheduledAssets++;
        }
      }
      const fontResults = await runWithConcurrency(
        remoteFontUrls,
        maxConcurrency,
        async (url) => {
          throwIfAborted(signal);
          return {
            url,
            base64: bytesToBase64(
              await loadBinaryResource(url, budget, signal, security),
            ),
          };
        },
      );

      throwIfAborted(signal);

      for (const res of fontResults) {
        if (res.status === "fulfilled") {
          fontBytesByUrl.set(res.value.url, res.value.base64);
        }
      }

      const seenFontKeys = new Set<string>();
      for (const spec of fontSpecs) {
        const base64 = fontBytesByUrl.get(spec.resolvedUrl);
        if (!base64) {
          continue;
        }
        const dedupKey =
          `${spec.family}|${spec.weight}|${spec.italic}|${spec.resolvedUrl}`;
        if (seenFontKeys.has(dedupKey)) {
          continue;
        }
        seenFontKeys.add(dedupKey);
        customFonts.push({
          family: spec.family,
          weight: spec.weight,
          italic: spec.italic,
          base64,
        });
      }
    }
  }

  return {
    images,
    extraCss: fetchedStylesheets.map((s) => s.css),
    customFonts,
  };
}
