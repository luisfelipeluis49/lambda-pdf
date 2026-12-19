/**
 * PDF structural and text inspection powered by `pdfinfo`, `pdftotext`,
 * and direct raw latin1 byte scans of PDF dictionary markers.
 */

import type { PdfInspectionMetrics } from "../schema.ts";
import { round2 } from "./stats.ts";

const textDecoder = new TextDecoder("utf-8", { fatal: false });
const latin1Decoder = new TextDecoder("latin1");

const PAGES_RE = /^Pages:\s+(\d+)/m;
const PAGE_SIZE_RE = /^Page size:\s+([\d.]+)\s*x\s*([\d.]+)\s*pts/m;
const TAGGED_RE = /^Tagged:\s*(yes|no)/im;
const OUTLINES_RE = /\/Outlines\b/;
const STRUCT_TREE_ROOT_RE = /\/StructTreeRoot\b/;
const URI_LINK_RE = /\/URI\s*\(/g;
const INTERNAL_D_ARRAY_RE = /\/D\s*\[/g;
const INTERNAL_DEST_RE = /\/Dest\b/g;

function countMatches(input: string, regex: RegExp): number {
  const matches = input.match(regex);
  return matches === null ? 0 : matches.length;
}

function countWords(text: string): number {
  const trimmed = text.trim();
  if (trimmed.length === 0) {
    return 0;
  }
  return trimmed.split(/\s+/).filter((t) => /[\p{L}\p{N}]/u.test(t)).length;
}

async function runTextCommand(
  cmd: string,
  args: string[],
): Promise<string> {
  const output = await new Deno.Command(cmd, {
    args,
    stdout: "piped",
    stderr: "piped",
  }).output();
  if (!output.success) {
    const stderr = textDecoder.decode(output.stderr).trim();
    throw new Error(
      `${cmd} ${args.join(" ")} failed (exit ${output.code}): ${stderr}`,
    );
  }
  return textDecoder.decode(output.stdout);
}

/**
 * Inspects generated PDF bytes using Poppler CLI tools (`pdfinfo`, `pdftotext`)
 * and raw PDF byte markers for outlines, accessibility tags, URI links, and
 * internal destinations.
 */
export async function inspectPdfBuffer(
  bytes: Uint8Array,
): Promise<{ metrics: PdfInspectionMetrics; extractedText: string }> {
  const tempPath = await Deno.makeTempFile({
    prefix: "lambda-pdf-inspect-",
    suffix: ".pdf",
  });

  try {
    await Deno.writeFile(tempPath, bytes);

    const [infoText, extractedText] = await Promise.all([
      runTextCommand("pdfinfo", [tempPath]),
      runTextCommand("pdftotext", [tempPath, "-"]),
    ]);

    const pagesMatch = PAGES_RE.exec(infoText);
    const sizeMatch = PAGE_SIZE_RE.exec(infoText);
    const taggedMatch = TAGGED_RE.exec(infoText);

    const raw = latin1Decoder.decode(bytes);
    const pages = pagesMatch ? Number.parseInt(pagesMatch[1], 10) : 0;
    const widthPt = sizeMatch ? round2(Number.parseFloat(sizeMatch[1])) : 0;
    const heightPt = sizeMatch ? round2(Number.parseFloat(sizeMatch[2])) : 0;
    const tagged = (taggedMatch && taggedMatch[1].toLowerCase() === "yes") ||
      STRUCT_TREE_ROOT_RE.test(raw);
    const hasOutline = OUTLINES_RE.test(raw);
    const uriLinkCount = countMatches(raw, URI_LINK_RE);
    const internalDestCount = countMatches(raw, INTERNAL_D_ARRAY_RE) +
      countMatches(raw, INTERNAL_DEST_RE);

    const metrics: PdfInspectionMetrics = {
      bytes: bytes.byteLength,
      sizeKb: round2(bytes.byteLength / 1024),
      pages,
      widthPt,
      heightPt,
      tagged,
      hasOutline,
      uriLinkCount,
      internalDestCount,
      wordCount: countWords(extractedText),
    };

    return { metrics, extractedText };
  } finally {
    try {
      await Deno.remove(tempPath);
    } catch {
      // Ignore temp cleanup error.
    }
  }
}
