/**
 * Cold-start benchmark worker for real Puppeteer (`npm:puppeteer-core@24.43.1`,
 * https://pptr.dev/) driving headless Chromium.
 *
 * Usage:
 *   deno run -A benchmarks/workers/cold_chromium.ts \
 *     --html-file <path> --opts-json <json> --chrome-path <path> [--media-type print|screen]
 */

import type {
  Browser,
  PDFOptions as PuppeteerPdfOptions,
} from "npm:puppeteer-core@24.43.1";
import type { PDFOptions } from "../../mod.ts";
import { measureProcessTreePssKb } from "../lib/resource_harness.ts";
import { round2 } from "../lib/stats.ts";

const CHROME_ARGS = [
  "--no-sandbox",
  "--disable-setuid-sandbox",
  "--disable-dev-shm-usage",
  "--disable-gpu",
];

function parseArgs(argv: string[]): {
  htmlFile: string;
  optsJson: string;
  chromePath: string;
  mediaType: "print" | "screen";
} {
  let htmlFile = "";
  let optsJson = "{}";
  let chromePath = "";
  let mediaType: "print" | "screen" = "print";

  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--html-file" && argv[i + 1]) {
      htmlFile = argv[++i];
    } else if (arg === "--opts-json" && argv[i + 1]) {
      optsJson = argv[++i];
    } else if (arg === "--chrome-path" && argv[i + 1]) {
      chromePath = argv[++i];
    } else if (arg === "--media-type" && argv[i + 1]) {
      const val = argv[++i];
      if (val === "screen" || val === "print") {
        mediaType = val;
      }
    }
  }
  if (!htmlFile || !chromePath) {
    throw new Error("Missing required --html-file or --chrome-path argument.");
  }
  return { htmlFile, optsJson, chromePath, mediaType };
}

async function main(): Promise<void> {
  const { htmlFile, optsJson, chromePath, mediaType } = parseArgs(Deno.args);
  const html = await Deno.readTextFile(htmlFile);
  const opts = JSON.parse(optsJson) as PDFOptions;

  const profileDir = await Deno.makeTempDir({ prefix: "pptr-cold-" });
  const tTotal0 = performance.now();
  let browser: Browser | null = null;
  let browserPid: number | undefined;

  try {
    const tImport0 = performance.now();
    const { default: puppeteer } = await import("npm:puppeteer-core@24.43.1");
    const importMs = performance.now() - tImport0;

    const tLaunch0 = performance.now();
    browser = await puppeteer.launch({
      executablePath: chromePath,
      headless: true,
      userDataDir: profileDir,
      args: CHROME_ARGS,
    });
    const launchMs = performance.now() - tLaunch0;
    browserPid = browser.process()?.pid;

    const tPage0 = performance.now();
    const page = await browser.newPage();
    const newPageMs = performance.now() - tPage0;

    const tContent0 = performance.now();
    await page.emulateMediaType(mediaType);
    await page.setContent(html, { waitUntil: "load" });
    const setContentMs = performance.now() - tContent0;

    const tPdf0 = performance.now();
    const pdfBytes = await page.pdf(opts as unknown as PuppeteerPdfOptions);
    const pdfMs = performance.now() - tPdf0;

    if (
      pdfBytes.byteLength < 5 ||
      new TextDecoder().decode(pdfBytes.subarray(0, 5)) !== "%PDF-"
    ) {
      throw new Error(
        `Invalid Puppeteer PDF output (${pdfBytes.byteLength} bytes).`,
      );
    }

    const pssKb = await measureProcessTreePssKb(Deno.pid);

    const tClose0 = performance.now();
    await page.close();
    await browser.close();
    browser = null;
    const closeMs = performance.now() - tClose0;
    const totalMs = performance.now() - tTotal0;

    console.log(JSON.stringify({
      engine: "chromium",
      competitorLabel: "Puppeteer (pptr.dev)",
      importMs: round2(importMs),
      launchMs: round2(launchMs),
      newPageMs: round2(newPageMs),
      setContentMs: round2(setContentMs),
      pdfMs: round2(pdfMs),
      closeMs: round2(closeMs),
      totalMs: round2(totalMs),
      peakPssMb: round2(pssKb / 1024),
      pdfBytes: pdfBytes.byteLength,
    }));
  } finally {
    if (browser) {
      await browser.close().catch(() => undefined);
      if (browserPid !== undefined) {
        try {
          Deno.kill(browserPid, "SIGKILL");
        } catch {
          // Process already exited.
        }
      }
    }
    await Deno.remove(profileDir, { recursive: true }).catch(() => undefined);
  }
}

await main();
