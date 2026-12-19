/**
 * Cold-start benchmark worker for headless Chromium via native CDP.
 *
 * Usage:
 *   deno run -A benchmarks/workers/cold_chromium.ts \
 *     --html-file <path> --opts-json <json> --chrome-path <path> [--media-type print|screen]
 */

import type { PDFOptions } from "../../mod.ts";
import { CdpBrowser } from "../lib/chromium_runner.ts";
import { measureProcessTreePssKb } from "../lib/resource_harness.ts";
import { round2 } from "../lib/stats.ts";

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

  const profileDir = await Deno.makeTempDir({ prefix: "cdp-cold-" });
  const tTotal0 = performance.now();
  let browser: CdpBrowser | null = null;

  try {
    const tLaunch0 = performance.now();
    browser = await CdpBrowser.launch(chromePath, profileDir);
    const launchMs = performance.now() - tLaunch0;

    const render = await browser.renderPdf(html, opts, mediaType);
    if (
      render.bytes.byteLength < 5 ||
      new TextDecoder().decode(render.bytes.subarray(0, 5)) !== "%PDF-"
    ) {
      throw new Error(
        `Invalid Chromium PDF output (${render.bytes.byteLength} bytes).`,
      );
    }

    const pssKb = await measureProcessTreePssKb(browser.pid);

    const tClose0 = performance.now();
    await browser.close();
    browser = null;
    const closeMs = performance.now() - tClose0;
    const totalMs = performance.now() - tTotal0;

    console.log(JSON.stringify({
      engine: "chromium",
      launchMs: round2(launchMs),
      newPageMs: render.newPageMs,
      setContentMs: render.setContentMs,
      pdfMs: render.pdfMs,
      closeMs: round2(closeMs),
      totalMs: round2(totalMs),
      peakPssMb: round2(pssKb / 1024),
      pdfBytes: render.bytes.byteLength,
    }));
  } finally {
    if (browser) {
      await browser.close().catch(() => undefined);
    }
    await Deno.remove(profileDir, { recursive: true }).catch(() => undefined);
  }
}

await main();
