/**
 * Paper format dimensions, CSS length parsing, scale validation, and page range
 * parsing helpers matching Puppeteer's PDF specification.
 *
 * @module
 */

import type { LowerCasePaperFormat, PDFOptions } from "./types.ts";

/** CSS reference pixel density (pixels per inch). */
export const CSS_DPI: number = 96;

/** Native PDF point density (points per inch). */
export const PDF_DPI: number = 72;

/** Conversion factor from 96-DPI CSS pixels to 72-DPI PDF points (`0.75`). */
export const PX_TO_PT: number = PDF_DPI / CSS_DPI;

/** Conversion factor from 72-DPI PDF points to 96-DPI CSS pixels (`96 / 72`). */
export const PT_TO_PX: number = CSS_DPI / PDF_DPI;

/** Width and height pair for a paper size. */
export interface PaperDimensions {
  /** Paper width. */
  readonly width: number;
  /** Paper height. */
  readonly height: number;
}

/**
 * Exact Puppeteer paper format dimensions in inches.
 */
export const PAPER_FORMATS_INCHES: Readonly<
  Record<LowerCasePaperFormat, PaperDimensions>
> = {
  letter: { width: 8.5, height: 11 },
  legal: { width: 8.5, height: 14 },
  tabloid: { width: 11, height: 17 },
  ledger: { width: 17, height: 11 },
  a0: { width: 33.1102, height: 46.811 },
  a1: { width: 23.3858, height: 33.1102 },
  a2: { width: 16.5354, height: 23.3858 },
  a3: { width: 11.6929, height: 16.5354 },
  a4: { width: 8.2677, height: 11.6929 },
  a5: { width: 5.8268, height: 8.2677 },
  a6: { width: 4.1339, height: 5.8268 },
};

/**
 * Converts inches to 96-DPI CSS pixels.
 */
export function inchesToPx(inches: number): number {
  return inches * CSS_DPI;
}

/**
 * Converts inches to 72-DPI PDF points.
 */
export function inchesToPt(inches: number): number {
  return inches * PDF_DPI;
}

/**
 * Exact Puppeteer paper format dimensions in 96-DPI CSS pixels (`inches * 96`).
 */
export const PAPER_FORMATS_PX: Readonly<
  Record<LowerCasePaperFormat, PaperDimensions>
> = {
  letter: {
    width: PAPER_FORMATS_INCHES.letter.width * CSS_DPI,
    height: PAPER_FORMATS_INCHES.letter.height * CSS_DPI,
  },
  legal: {
    width: PAPER_FORMATS_INCHES.legal.width * CSS_DPI,
    height: PAPER_FORMATS_INCHES.legal.height * CSS_DPI,
  },
  tabloid: {
    width: PAPER_FORMATS_INCHES.tabloid.width * CSS_DPI,
    height: PAPER_FORMATS_INCHES.tabloid.height * CSS_DPI,
  },
  ledger: {
    width: PAPER_FORMATS_INCHES.ledger.width * CSS_DPI,
    height: PAPER_FORMATS_INCHES.ledger.height * CSS_DPI,
  },
  a0: {
    width: PAPER_FORMATS_INCHES.a0.width * CSS_DPI,
    height: PAPER_FORMATS_INCHES.a0.height * CSS_DPI,
  },
  a1: {
    width: PAPER_FORMATS_INCHES.a1.width * CSS_DPI,
    height: PAPER_FORMATS_INCHES.a1.height * CSS_DPI,
  },
  a2: {
    width: PAPER_FORMATS_INCHES.a2.width * CSS_DPI,
    height: PAPER_FORMATS_INCHES.a2.height * CSS_DPI,
  },
  a3: {
    width: PAPER_FORMATS_INCHES.a3.width * CSS_DPI,
    height: PAPER_FORMATS_INCHES.a3.height * CSS_DPI,
  },
  a4: {
    width: PAPER_FORMATS_INCHES.a4.width * CSS_DPI,
    height: PAPER_FORMATS_INCHES.a4.height * CSS_DPI,
  },
  a5: {
    width: PAPER_FORMATS_INCHES.a5.width * CSS_DPI,
    height: PAPER_FORMATS_INCHES.a5.height * CSS_DPI,
  },
  a6: {
    width: PAPER_FORMATS_INCHES.a6.width * CSS_DPI,
    height: PAPER_FORMATS_INCHES.a6.height * CSS_DPI,
  },
};

/**
 * Exact Puppeteer paper format dimensions in 72-DPI PDF points (`inches * 72`).
 */
export const PAPER_FORMATS_PT: Readonly<
  Record<LowerCasePaperFormat, PaperDimensions>
> = {
  letter: {
    width: PAPER_FORMATS_INCHES.letter.width * PDF_DPI,
    height: PAPER_FORMATS_INCHES.letter.height * PDF_DPI,
  },
  legal: {
    width: PAPER_FORMATS_INCHES.legal.width * PDF_DPI,
    height: PAPER_FORMATS_INCHES.legal.height * PDF_DPI,
  },
  tabloid: {
    width: PAPER_FORMATS_INCHES.tabloid.width * PDF_DPI,
    height: PAPER_FORMATS_INCHES.tabloid.height * PDF_DPI,
  },
  ledger: {
    width: PAPER_FORMATS_INCHES.ledger.width * PDF_DPI,
    height: PAPER_FORMATS_INCHES.ledger.height * PDF_DPI,
  },
  a0: {
    width: PAPER_FORMATS_INCHES.a0.width * PDF_DPI,
    height: PAPER_FORMATS_INCHES.a0.height * PDF_DPI,
  },
  a1: {
    width: PAPER_FORMATS_INCHES.a1.width * PDF_DPI,
    height: PAPER_FORMATS_INCHES.a1.height * PDF_DPI,
  },
  a2: {
    width: PAPER_FORMATS_INCHES.a2.width * PDF_DPI,
    height: PAPER_FORMATS_INCHES.a2.height * PDF_DPI,
  },
  a3: {
    width: PAPER_FORMATS_INCHES.a3.width * PDF_DPI,
    height: PAPER_FORMATS_INCHES.a3.height * PDF_DPI,
  },
  a4: {
    width: PAPER_FORMATS_INCHES.a4.width * PDF_DPI,
    height: PAPER_FORMATS_INCHES.a4.height * PDF_DPI,
  },
  a5: {
    width: PAPER_FORMATS_INCHES.a5.width * PDF_DPI,
    height: PAPER_FORMATS_INCHES.a5.height * PDF_DPI,
  },
  a6: {
    width: PAPER_FORMATS_INCHES.a6.width * PDF_DPI,
    height: PAPER_FORMATS_INCHES.a6.height * PDF_DPI,
  },
};

const UNIT_TO_PX: Readonly<Record<string, number>> = {
  "": 1,
  px: 1,
  in: CSS_DPI,
  cm: CSS_DPI / 2.54,
  mm: CSS_DPI / 25.4,
  pt: CSS_DPI / PDF_DPI,
  pc: 16,
};

const CSS_LENGTH_RE = /^([+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?)\s*([a-z%]*)$/i;

/**
 * Parses a CSS length value (number or string with optional unit) into 96-DPI
 * CSS pixels.
 *
 * Supported units: `px`, `in`, `cm`, `mm`, `pt`, `pc`, or a unitless number
 * (treated as `px`).
 *
 * @throws {TypeError} If the value is not a valid non-negative length or uses
 * an unsupported unit.
 */
export function parseCssLengthToPx(
  value: string | number | undefined,
  defaultPx?: number,
): number {
  if (value === undefined) {
    if (defaultPx !== undefined) {
      return defaultPx;
    }
    throw new TypeError("CSS length value is required.");
  }

  if (typeof value === "number") {
    if (!Number.isFinite(value) || value < 0) {
      throw new TypeError(
        `Invalid CSS length "${value}": expected a finite non-negative number.`,
      );
    }
    return value;
  }

  if (typeof value !== "string") {
    throw new TypeError(
      `Invalid CSS length type "${typeof value}": expected a number or string.`,
    );
  }

  const trimmed = value.trim();
  if (trimmed === "") {
    if (defaultPx !== undefined) {
      return defaultPx;
    }
    throw new TypeError("Invalid CSS length: empty string.");
  }

  const match = CSS_LENGTH_RE.exec(trimmed);
  if (!match) {
    throw new TypeError(
      `Invalid CSS length "${value}": expected a number with optional unit (px, in, cm, mm, pt, pc).`,
    );
  }

  const numeric = Number(match[1]);
  if (!Number.isFinite(numeric) || numeric < 0) {
    throw new TypeError(
      `Invalid CSS length "${value}": value must be a finite non-negative number.`,
    );
  }

  const unit = match[2].toLowerCase();
  if (!Object.hasOwn(UNIT_TO_PX, unit)) {
    throw new TypeError(
      `Unsupported CSS length unit "${
        match[2]
      }" in "${value}". Supported units: px, in, cm, mm, pt, pc.`,
    );
  }

  return numeric * UNIT_TO_PX[unit];
}

/**
 * Resolved paper dimensions in 96-DPI CSS pixels.
 */
export interface ResolvedPaperDimensionsPx {
  /** Resolved paper width in CSS pixels (after `landscape` swap). */
  widthPx: number;
  /** Resolved paper height in CSS pixels (after `landscape` swap). */
  heightPx: number;
  /** True if `format`, `width`, or `height` was explicitly provided. */
  hasExplicitSize: boolean;
}

/**
 * Resolves paper dimensions in 96-DPI CSS pixels from {@link PDFOptions}.
 *
 * - If `format` is set (case-insensitive), it takes priority over `width` and
 *   `height`.
 * - Otherwise `width` and `height` are parsed, defaulting any missing axis to
 *   US Letter (`8.5in` x `11in`).
 * - If `landscape === true`, width and height are swapped.
 *
 * @throws {TypeError} If `format` is unknown or `width`/`height` is invalid.
 * @throws {RangeError} If the resolved paper width or height is `<= 0`.
 */
export function resolvePaperDimensionsPx(
  options: PDFOptions,
): ResolvedPaperDimensionsPx {
  const hasExplicitSize = options.format !== undefined ||
    options.width !== undefined ||
    options.height !== undefined;

  let widthPx: number;
  let heightPx: number;

  if (options.format !== undefined) {
    if (typeof options.format !== "string") {
      throw new TypeError(
        `Invalid paper format: expected a string, got ${typeof options
          .format}.`,
      );
    }
    const key = options.format.trim().toLowerCase();
    if (!Object.hasOwn(PAPER_FORMATS_INCHES, key)) {
      const supported = Object.keys(PAPER_FORMATS_INCHES).join(", ");
      throw new TypeError(
        `Unknown paper format "${options.format}". Supported formats: ${supported}.`,
      );
    }
    const dims = PAPER_FORMATS_INCHES[key as LowerCasePaperFormat];
    widthPx = dims.width * CSS_DPI;
    heightPx = dims.height * CSS_DPI;
  } else {
    widthPx = options.width !== undefined
      ? parseCssLengthToPx(options.width)
      : PAPER_FORMATS_PX.letter.width;
    heightPx = options.height !== undefined
      ? parseCssLengthToPx(options.height)
      : PAPER_FORMATS_PX.letter.height;
  }

  if (widthPx <= 0 || heightPx <= 0) {
    throw new RangeError(
      `Paper dimensions must be positive (got ${widthPx}px x ${heightPx}px).`,
    );
  }

  if (options.landscape === true) {
    const tmp = widthPx;
    widthPx = heightPx;
    heightPx = tmp;
  }

  return { widthPx, heightPx, hasExplicitSize };
}

/**
 * Validates the PDF `scale` option.
 *
 * Defaults to `1` when `undefined`.
 *
 * @throws {RangeError} If `scale` is not finite or is outside `[0.1, 2]`.
 */
export function validateScale(scale?: number): number {
  if (scale === undefined) {
    return 1;
  }
  if (
    typeof scale !== "number" ||
    !Number.isFinite(scale) ||
    scale < 0.1 ||
    scale > 2
  ) {
    throw new RangeError(
      `Invalid PDF scale "${scale}": scale must be a finite number between 0.1 and 2.`,
    );
  }
  return scale;
}

const SINGLE_PAGE_RE = /^\d+$/;
const PAGE_RANGE_RE = /^(\d*)-(\d*)$/;

/**
 * Parses a Puppeteer-compatible `pageRanges` string (e.g. `"1-3, 5, 7-"`,
 * `"-2"`) into a sorted, deduplicated array of 1-based page numbers within
 * `[1, totalPages]`.
 *
 * An empty or whitespace-only string returns all pages `[1, ..., totalPages]`.
 *
 * @throws {RangeError} If `totalPages` is invalid or `ranges` has invalid
 * syntax (non-numeric tokens, empty segments, page `< 1`, or inverted ranges).
 */
export function parsePageRanges(ranges: string, totalPages: number): number[] {
  if (!Number.isInteger(totalPages) || totalPages < 0) {
    throw new RangeError(
      `Invalid totalPages "${totalPages}": expected a non-negative integer.`,
    );
  }

  const trimmed = ranges.trim();
  if (trimmed === "") {
    const all: number[] = [];
    for (let i = 1; i <= totalPages; i++) {
      all.push(i);
    }
    return all;
  }

  const selected = new Set<number>();
  const parts = trimmed.split(",");

  for (const rawPart of parts) {
    const part = rawPart.trim();
    if (part === "") {
      throw new RangeError(
        `Invalid pageRanges "${ranges}": empty range segment.`,
      );
    }

    if (SINGLE_PAGE_RE.test(part)) {
      const page = Number(part);
      if (!Number.isSafeInteger(page) || page < 1) {
        throw new RangeError(
          `Invalid pageRanges "${ranges}": page number "${part}" must be >= 1.`,
        );
      }
      if (page <= totalPages) {
        selected.add(page);
      }
      continue;
    }

    const rangeMatch = PAGE_RANGE_RE.exec(part);
    if (!rangeMatch) {
      throw new RangeError(
        `Invalid pageRanges "${ranges}": malformed segment "${part}".`,
      );
    }

    const startStr = rangeMatch[1];
    const endStr = rangeMatch[2];
    if (startStr === "" && endStr === "") {
      throw new RangeError(
        `Invalid pageRanges "${ranges}": range "-" must specify at least a start or end page.`,
      );
    }

    const start = startStr === "" ? 1 : Number(startStr);
    const end = endStr === "" ? totalPages : Number(endStr);

    if (!Number.isSafeInteger(start) || start < 1) {
      throw new RangeError(
        `Invalid pageRanges "${ranges}": start page "${startStr}" must be >= 1.`,
      );
    }
    if (endStr !== "" && (!Number.isSafeInteger(end) || end < 1)) {
      throw new RangeError(
        `Invalid pageRanges "${ranges}": end page "${endStr}" must be >= 1.`,
      );
    }
    if (endStr !== "" && start > end) {
      throw new RangeError(
        `Invalid pageRanges "${ranges}": start page ${start} is greater than end page ${end}.`,
      );
    }

    const clampedEnd = Math.min(end, totalPages);
    for (let page = start; page <= clampedEnd; page++) {
      selected.add(page);
    }
  }

  return Array.from(selected).sort((a, b) => a - b);
}
