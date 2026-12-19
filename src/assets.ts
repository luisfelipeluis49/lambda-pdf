/**
 * Pure TypeScript asset pre-processor that fetches external stylesheets,
 * images, and `@font-face` fonts before invoking the I/O-free Rust Wasm engine.
 *
 * @module
 */

import {
  bytesToBase64,
  fetchBytes,
  fetchText,
  readFileBytes,
  readTextFile,
} from "./io.ts";
import type { NormalizedCustomFont } from "./types.ts";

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

function resolveAssetUrl(rawRef: string, baseUrl: string): string | null {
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

  const allowFile = baseUrl.startsWith("file://");

  if (isHttpUrl(trimmed)) {
    return trimmed;
  }
  if (trimmed.startsWith("file://")) {
    return allowFile ? trimmed : null;
  }

  if (!isRemoteOrFileUrl(baseUrl)) {
    return null;
  }

  try {
    const resolved = new URL(trimmed, baseUrl).href;
    if (isHttpUrl(resolved)) return resolved;
    if (resolved.startsWith("file://") && allowFile) return resolved;
    return null;
  } catch {
    return null;
  }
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

async function loadTextResource(
  url: string,
  signal?: AbortSignal,
): Promise<string> {
  if (url.startsWith("file://")) {
    return await readTextFile(fileUrlToPath(url));
  }
  return await fetchText(url, signal);
}

async function loadBinaryResource(
  url: string,
  signal?: AbortSignal,
): Promise<Uint8Array> {
  if (url.startsWith("file://")) {
    return await readFileBytes(fileUrlToPath(url));
  }
  return await fetchBytes(url, signal);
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
      const resolved = resolveAssetUrl(rawUrl, cssBaseUrl);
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
 */
export async function collectRemoteAssets(
  html: string,
  extraCss: string[],
  baseUrl: string,
  waitForFonts: boolean,
  signal?: AbortSignal,
): Promise<CollectedAssets> {
  throwIfAborted(signal);

  // 1. Discover external <link rel="stylesheet" href="..."> URLs (preserve order, deduplicate).
  const stylesheetUrls: string[] = [];
  const seenStylesheets = new Set<string>();
  LINK_TAG_RE.lastIndex = 0;
  let linkMatch: RegExpExecArray | null;
  while ((linkMatch = LINK_TAG_RE.exec(html)) !== null) {
    const attrs = parseTagAttributes(linkMatch[0]);
    const relTokens = (attrs.rel ?? "").toLowerCase().split(/\s+/);
    if (!relTokens.includes("stylesheet") || !attrs.href) {
      continue;
    }
    const resolved = resolveAssetUrl(attrs.href, baseUrl);
    if (resolved !== null && !seenStylesheets.has(resolved)) {
      seenStylesheets.add(resolved);
      stylesheetUrls.push(resolved);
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
    const resolved = resolveAssetUrl(rawSrc, baseUrl);
    if (resolved === null) {
      continue;
    }
    let refs = imageRefsByResolvedUrl.get(resolved);
    if (!refs) {
      refs = new Set<string>();
      imageRefsByResolvedUrl.set(resolved, refs);
    }
    refs.add(rawSrc);
  }

  // 3. Fetch stylesheets and images concurrently.
  const stylesheetPromises = stylesheetUrls.map(async (url) => ({
    url,
    css: await loadTextResource(url, signal),
  }));

  const uniqueImageUrls = Array.from(imageRefsByResolvedUrl.keys());
  const imagePromises = uniqueImageUrls.map(async (url) => ({
    url,
    base64: bytesToBase64(await loadBinaryResource(url, signal)),
  }));

  const [stylesheetResults, imageResults] = await Promise.all([
    Promise.allSettled(stylesheetPromises),
    Promise.allSettled(imagePromises),
  ]);

  throwIfAborted(signal);

  const fetchedStylesheets: Array<{ url: string; css: string }> = [];
  for (const res of stylesheetResults) {
    if (res.status === "fulfilled") {
      fetchedStylesheets.push(res.value);
    }
  }

  const images: Record<string, string> = {};
  for (const res of imageResults) {
    if (res.status === "fulfilled") {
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
      fontSpecs.push(...extractFontFaceSpecs(inlineCss, baseUrl));
    }
    for (const css of extraCss) {
      fontSpecs.push(...extractFontFaceSpecs(css, baseUrl));
    }
    for (const sheet of fetchedStylesheets) {
      fontSpecs.push(...extractFontFaceSpecs(sheet.css, sheet.url));
    }

    if (fontSpecs.length > 0) {
      const fontBytesByUrl = new Map<string, string>();
      const remoteFontUrls: string[] = [];
      for (const spec of fontSpecs) {
        if (spec.resolvedUrl.startsWith("data:inline;base64,")) {
          fontBytesByUrl.set(
            spec.resolvedUrl,
            spec.resolvedUrl.slice("data:inline;base64,".length),
          );
        } else if (!fontBytesByUrl.has(spec.resolvedUrl)) {
          remoteFontUrls.push(spec.resolvedUrl);
        }
      }
      const uniqueFontUrls = Array.from(new Set(remoteFontUrls));
      const fontResults = await Promise.allSettled(
        uniqueFontUrls.map(async (url) => ({
          url,
          base64: bytesToBase64(await loadBinaryResource(url, signal)),
        })),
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
