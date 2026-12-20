#!/usr/bin/env -S deno run -A
/**
 * CI validation gate for the GitHub Pages site (`docs/`).
 *
 * Verifies:
 * 1. `docs/data/results.json` exists, parses cleanly, and matches `benchmarks/results.json`.
 * 2. Zero NaN/null/zero-placeholder benchmark numbers.
 * 3. Every referenced preview PNG (`docs/assets/previews/*.png`), per-page OG PNGs (< 300 KB),
 *    and favicon/manifest assets exist and are non-empty.
 * 4. All required SEO, social-share, and AI-agent files exist (`index.html`, `docs.html`,
 *    `benchmarks.html`, `sitemap.xml`, `robots.txt`, `llms.txt`, `llms-full.txt`,
 *    `site.webmanifest`, `.nojekyll`).
 */

import { join } from "node:path";
import type { BenchmarkReport } from "../benchmarks/schema.ts";

const MAX_OG_PNG_BYTES = 300 * 1024;

function assert(cond: unknown, msg: string): asserts cond {
  if (!cond) {
    throw new Error(`verify_docs_data failed: ${msg}`);
  }
}

async function assertFileExists(
  path: string,
  minBytes = 1,
  maxBytes?: number,
): Promise<number> {
  const info = await Deno.stat(path).catch(() => null);
  assert(info && info.isFile, `Missing file: ${path}`);
  assert(info.size >= minBytes, `File too small (${info.size}B): ${path}`);
  if (maxBytes !== undefined) {
    assert(
      info.size < maxBytes,
      `File exceeds ceiling (${info.size}B >= ${maxBytes}B): ${path}`,
    );
  }
  return info.size;
}

async function main(): Promise<void> {
  const root = Deno.cwd();
  const docsDir = join(root, "docs");

  const requiredFiles = [
    ".nojekyll",
    "index.html",
    "playground.html",
    "playground.js",
    "docs.html",
    "benchmarks.html",
    "styles.css",
    "app.js",
    "wasm/lambda_pdf_wasm_runtime.mjs",
    "wasm/lambda_pdf_wasm.wasm",
    "robots.txt",
    "sitemap.xml",
    "llms.txt",
    "llms-full.txt",
    "site.webmanifest",
    "data/results.json",
    "assets/og-card.png",
    "assets/og-playground.png",
    "assets/og-benchmarks.png",
    "assets/og-docs.png",
    "assets/favicon.svg",
    "assets/favicon-32.png",
    "assets/apple-touch-icon.png",
    "assets/favicon-192.png",
    "assets/favicon-512.png",
  ];
  for (const rel of requiredFiles) {
    await assertFileExists(join(docsDir, rel), rel === ".nojekyll" ? 0 : 10);
  }

  // WhatsApp / X / LinkedIn fast-preview ceiling (< 300 KB per OG card)
  for (
    const ogPng of [
      "assets/og-card.png",
      "assets/og-playground.png",
      "assets/og-benchmarks.png",
      "assets/og-docs.png",
    ]
  ) {
    await assertFileExists(join(docsDir, ogPng), 1024, MAX_OG_PNG_BYTES);
  }

  // Validate site.webmanifest parses cleanly as JSON
  const manifestRaw = await Deno.readTextFile(
    join(docsDir, "site.webmanifest"),
  );
  const manifest = JSON.parse(manifestRaw) as {
    name?: string;
    icons?: unknown[];
  };
  assert(
    typeof manifest.name === "string" && manifest.name.length > 0 &&
      Array.isArray(manifest.icons) && manifest.icons.length >= 2,
    "Invalid site.webmanifest structure",
  );

  const docsJsonRaw = await Deno.readTextFile(
    join(docsDir, "data", "results.json"),
  );
  const benchJsonRaw = await Deno.readTextFile(
    join(root, "benchmarks", "results.json"),
  );
  assert(
    docsJsonRaw === benchJsonRaw,
    "docs/data/results.json is out of sync with benchmarks/results.json — re-run `deno task bench`",
  );

  const report = JSON.parse(docsJsonRaw) as BenchmarkReport;
  assert(
    report.complexityWorkloads.length === 6,
    `Expected 6 complexity tiers, got ${report.complexityWorkloads.length}`,
  );
  assert(
    report.cloudflareWorkers && report.cloudflareWorkers.fitsFreePlan,
    "Missing or invalid cloudflareWorkers benchmark data",
  );
  assert(
    report.lambdaTiers.length === 5,
    `Expected 5 Lambda memory tiers, got ${report.lambdaTiers.length}`,
  );
  assert(
    report.coldStarts.length >= 3,
    `Expected >= 3 cold-start profiles, got ${report.coldStarts.length}`,
  );
  assert(
    report.packageSize.lambdaPdfInlineEsmMb > 0 &&
      report.packageSize.lambdaPdfInlineEsmMb < 18,
    "Invalid inline ESM MB",
  );

  const allComparisons = [...report.complexityWorkloads];

  for (const w of allComparisons) {
    assert(
      Number.isFinite(w.lambdaPdf.warmP50Ms) && w.lambdaPdf.warmP50Ms > 0,
      `Invalid lambda-pdf warmP50Ms on ${w.id}`,
    );
    assert(
      Number.isFinite(w.chromium.warmP50Ms) && w.chromium.warmP50Ms > 0,
      `Invalid chromium warmP50Ms on ${w.id}`,
    );
    assert(
      w.lambdaPdf.pdf.pages >= 1,
      `Invalid lambda-pdf page count on ${w.id}`,
    );
    assert(
      w.chromium.pdf.pages >= 1,
      `Invalid chromium page count on ${w.id}`,
    );
    await assertFileExists(join(docsDir, w.comparison.previewLambdaPdf), 500);
    await assertFileExists(join(docsDir, w.comparison.previewChromium), 500);
    await assertFileExists(join(docsDir, w.comparison.previewDiff), 500);
  }

  // Verify SEO, social-share, favicon, and AI-agent essentials in all 4 HTML pages
  for (
    const page of [
      "index.html",
      "playground.html",
      "docs.html",
      "benchmarks.html",
    ]
  ) {
    const html = await Deno.readTextFile(join(docsDir, page));
    assert(html.includes("<title>"), `${page} missing <title>`);
    assert(
      html.includes('name="description"'),
      `${page} missing meta description`,
    );
    assert(html.includes('rel="canonical"'), `${page} missing canonical link`);
    assert(
      html.includes('property="og:title"'),
      `${page} missing Open Graph title`,
    );
    assert(
      html.includes('property="og:image:type"'),
      `${page} missing og:image:type`,
    );
    assert(
      html.includes('property="og:image:alt"'),
      `${page} missing og:image:alt`,
    );
    assert(
      html.includes('name="twitter:card"'),
      `${page} missing twitter:card`,
    );
    assert(
      html.includes('name="twitter:image:alt"'),
      `${page} missing twitter:image:alt`,
    );
    assert(html.includes("llms.txt"), `${page} missing llms.txt reference`);
    assert(
      html.includes("apple-touch-icon"),
      `${page} missing apple-touch-icon link`,
    );
    assert(
      html.includes("application/ld+json"),
      `${page} missing JSON-LD structured data`,
    );
  }

  console.log(
    `verify_docs_data OK: ${report.complexityWorkloads.length} tiers, ${
      allComparisons.length * 3
    } preview PNGs, 4 OG cards (<300 KB), playground Wasm assets, favicons, llms.txt & all SEO checks passed.`,
  );
}

await main();
