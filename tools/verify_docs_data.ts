#!/usr/bin/env -S deno run -A
/**
 * CI validation gate for the GitHub Pages site (`docs/`).
 *
 * Verifies:
 * 1. `docs/data/results.json` exists, parses cleanly, and matches `benchmarks/results.json`.
 * 2. Zero NaN/null/zero-placeholder benchmark numbers.
 * 3. Every referenced preview PNG (`docs/assets/previews/*.png`) and `docs/assets/og-card.png` exists and is non-empty.
 * 4. All required SEO files exist (`index.html`, `docs.html`, `benchmarks.html`, `sitemap.xml`, `robots.txt`, `.nojekyll`).
 */

import { join } from "node:path";
import type { BenchmarkReport } from "../benchmarks/schema.ts";

function assert(cond: unknown, msg: string): asserts cond {
  if (!cond) {
    throw new Error(`verify_docs_data failed: ${msg}`);
  }
}

async function assertFileExists(path: string, minBytes = 1): Promise<void> {
  const info = await Deno.stat(path).catch(() => null);
  assert(info && info.isFile, `Missing file: ${path}`);
  assert(info.size >= minBytes, `File too small (${info.size}B): ${path}`);
}

async function main(): Promise<void> {
  const root = Deno.cwd();
  const docsDir = join(root, "docs");

  const requiredFiles = [
    ".nojekyll",
    "index.html",
    "docs.html",
    "benchmarks.html",
    "styles.css",
    "app.js",
    "robots.txt",
    "sitemap.xml",
    "data/results.json",
    "assets/og-card.png",
  ];
  for (const rel of requiredFiles) {
    await assertFileExists(join(docsDir, rel), rel === ".nojekyll" ? 0 : 10);
  }

  const docsJsonRaw = await Deno.readTextFile(join(docsDir, "data", "results.json"));
  const benchJsonRaw = await Deno.readTextFile(join(root, "benchmarks", "results.json"));
  assert(
    docsJsonRaw === benchJsonRaw,
    "docs/data/results.json is out of sync with benchmarks/results.json — re-run `deno task bench`",
  );

  const report = JSON.parse(docsJsonRaw) as BenchmarkReport;
  assert(report.complexityWorkloads.length === 6, `Expected 6 complexity tiers, got ${report.complexityWorkloads.length}`);
  assert(report.migratedRepos.length === 4, `Expected 4 migrated repos, got ${report.migratedRepos.length}`);
  assert(report.lambdaTiers.length === 5, `Expected 5 Lambda memory tiers, got ${report.lambdaTiers.length}`);
  assert(report.coldStarts.length >= 3, `Expected >= 3 cold-start profiles, got ${report.coldStarts.length}`);
  assert(report.packageSize.lambdaPdfInlineEsmMb > 0 && report.packageSize.lambdaPdfInlineEsmMb < 18, "Invalid inline ESM MB");

  const allComparisons = [
    ...report.complexityWorkloads,
    ...report.migratedRepos.map((r) => r.benchmark),
  ];

  for (const w of allComparisons) {
    assert(Number.isFinite(w.lambdaPdf.warmP50Ms) && w.lambdaPdf.warmP50Ms > 0, `Invalid lambda-pdf warmP50Ms on ${w.id}`);
    assert(Number.isFinite(w.chromium.warmP50Ms) && w.chromium.warmP50Ms > 0, `Invalid chromium warmP50Ms on ${w.id}`);
    assert(w.lambdaPdf.pdf.pages >= 1, `Invalid lambda-pdf page count on ${w.id}`);
    assert(w.chromium.pdf.pages >= 1, `Invalid chromium page count on ${w.id}`);
    await assertFileExists(join(docsDir, w.comparison.previewLambdaPdf), 500);
    await assertFileExists(join(docsDir, w.comparison.previewChromium), 500);
    await assertFileExists(join(docsDir, w.comparison.previewDiff), 500);
  }

  // Verify SEO essentials in all 3 HTML pages
  for (const page of ["index.html", "docs.html", "benchmarks.html"]) {
    const html = await Deno.readTextFile(join(docsDir, page));
    assert(html.includes("<title>"), `${page} missing <title>`);
    assert(html.includes('name="description"'), `${page} missing meta description`);
    assert(html.includes('rel="canonical"'), `${page} missing canonical link`);
    assert(html.includes('property="og:title"'), `${page} missing Open Graph title`);
    assert(html.includes("application/ld+json"), `${page} missing JSON-LD structured data`);
  }

  console.log(
    `verify_docs_data OK: ${report.complexityWorkloads.length} tiers, ${report.migratedRepos.length} migrated repos, ${allComparisons.length * 3} preview PNGs, all SEO checks passed.`,
  );
}

await main();
