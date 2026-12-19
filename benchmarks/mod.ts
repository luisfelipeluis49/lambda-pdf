#!/usr/bin/env -S deno run -A
/**
 * Master benchmark & comparison orchestrator for `@pdfs/lambda-pdf`.
 *
 * Runs:
 * 1. Disk & AWS Lambda deployment footprint audit (`package_size_audit.ts`)
 * 2. Cloud Function environment simulation (`cloud_bench.ts`):
 *    - Cold starts (Deno, Node.js, Headless Chromium)
 *    - Warm steady-state loop + memory leak OLS slope
 *    - AWS Lambda memory tier survival (`128, 256, 512, 1024, 2048 MB`)
 * 3. Side-by-side comparison of all 6 Complexity Tiers (`benchmarks/fixtures/`)
 * 4. Side-by-side comparison of all 4 real cloned public Puppeteer repos (`migrations/`)
 * 5. AWS Lambda 1M-PDF cost model (`cost_model.ts`)
 * 6. Writes `benchmarks/results.json`, `docs/data/results.json`, and `docs/assets/previews/*.png`
 */

import { join } from "node:path";
import type {
  BenchmarkReport,
  MigratedRepoCaseStudy,
  WorkloadComparison,
} from "./schema.ts";
import { COMPLEXITY_FIXTURES } from "./fixtures/index.ts";
import { loadMigratedRepoWorkloads } from "../migrations/manifest.ts";
import { findChromiumExecutable } from "./lib/chromium_runner.ts";
import { auditPackageSizes } from "./package_size_audit.ts";
import { runCloudBench } from "./cloud_bench.ts";
import { compareWorkload } from "./compare_pdfs.ts";
import {
  buildCompetitorSummary,
  buildCostModel,
  CURRENCY_RATES,
  PRICING_ASSUMPTIONS,
} from "./cost_model.ts";

const PUPPETEER_VERSION = "24.43.1";
const PLAYWRIGHT_VERSION = "1.66.1";

async function detectCpuModel(): Promise<string> {
  try {
    const info = await Deno.readTextFile("/proc/cpuinfo");
    const line = info.split("\n").find((l) => l.startsWith("model name"));
    if (line) {
      return line.split(":").slice(1).join(":").trim();
    }
  } catch {
    // ignore
  }
  return "Unknown CPU";
}

async function detectNodeVersion(): Promise<string> {
  try {
    const out = await new Deno.Command("node", { args: ["--version"] })
      .output();
    if (out.success) {
      return new TextDecoder().decode(out.stdout).trim();
    }
  } catch {
    // ignore
  }
  return "unavailable";
}

async function main(): Promise<void> {
  const repoRoot = Deno.cwd();
  const previewDir = join(repoRoot, "docs", "assets", "previews");
  await Deno.mkdir(previewDir, { recursive: true });
  await Deno.mkdir(join(repoRoot, "docs", "data"), { recursive: true });

  console.log(
    "=== @pdfs/lambda-pdf Cloud Function Benchmark & Migration Suite ===",
  );

  const denoJson = JSON.parse(
    await Deno.readTextFile(join(repoRoot, "deno.json")),
  );
  const chromium = await findChromiumExecutable();
  console.log(
    `Detected Chromium: ${chromium.version} (${chromium.dirSizeMb} MB) at ${chromium.path}`,
  );

  // 1. Package size audit
  console.log("\n[1/5] Auditing deployment package sizes...");
  const packageSize = await auditPackageSizes(repoRoot, chromium.dirSizeMb);
  console.log(
    `  lambda-pdf inline ESM: ${packageSize.lambdaPdfInlineEsmMb} MB | Chromium dir: ${packageSize.chromiumBinaryDirMb} MB`,
  );

  // 2. Cloud Function Simulation (uses Tier 2 Business Invoice as canonical serverless workload)
  const canonicalFixture = COMPLEXITY_FIXTURES[1] ?? COMPLEXITY_FIXTURES[0];
  console.log(
    `\n[2/5] Running Cloud Function simulation on ${canonicalFixture.id}...`,
  );
  const cloudResult = await runCloudBench({
    html: canonicalFixture.html,
    pdfOptions: canonicalFixture.pdfOptions,
    mediaType: canonicalFixture.mediaType,
    pages: 1,
    chromiumPath: chromium.path,
    coldRuns: 5,
    warmLambdaIterations: 30,
    warmChromiumIterations: 15,
  });

  // 3. Compare all 6 Complexity Tiers
  console.log("\n[3/5] Benchmarking & comparing 6 complexity tiers...");
  const complexityWorkloads: WorkloadComparison[] = [];
  for (const fixture of COMPLEXITY_FIXTURES) {
    console.log(`  -> Tier ${fixture.tier}: ${fixture.name} (${fixture.id})`);
    const iters = fixture.tier >= 5 ? 3 : 6;
    const cmp = await compareWorkload(
      {
        id: fixture.id,
        tier: fixture.tier,
        name: fixture.name,
        category: fixture.category,
        description: fixture.description,
        html: fixture.html,
        pdfOptions: fixture.pdfOptions,
        mediaType: fixture.mediaType,
      },
      chromium.path,
      previewDir,
      iters,
    );
    console.log(
      `     lambda-pdf=${cmp.lambdaPdf.warmP50Ms}ms (${cmp.lambdaPdf.pdf.pages}p) | ` +
        `chromium=${cmp.chromium.warmP50Ms}ms (${cmp.chromium.pdf.pages}p) | ` +
        `warm=${cmp.speedupWarm}x | jaccard=${cmp.comparison.textJaccard} | ssim=${cmp.comparison.visualSsim}`,
    );
    complexityWorkloads.push(cmp);
  }

  // 4. Compare all 4 Real Cloned & Migrated Public GitHub Repositories
  console.log(
    "\n[4/5] Benchmarking & comparing 4 migrated public Puppeteer repos...",
  );
  const repoWorkloads = await loadMigratedRepoWorkloads();
  const migratedRepos: MigratedRepoCaseStudy[] = [];
  for (const repo of repoWorkloads) {
    console.log(`  -> ${repo.repoName} (${repo.id})`);
    const cmp = await compareWorkload(
      {
        id: repo.id,
        name: repo.repoName,
        category: repo.domain,
        description: repo.migrationNotes,
        html: repo.html,
        pdfOptions: repo.pdfOptions,
        mediaType: repo.mediaType,
      },
      chromium.path,
      previewDir,
      5,
    );
    console.log(
      `     lambda-pdf=${cmp.lambdaPdf.warmP50Ms}ms (${cmp.lambdaPdf.pdf.pages}p) | ` +
        `chromium=${cmp.chromium.warmP50Ms}ms (${cmp.chromium.pdf.pages}p) | ` +
        `cold=${cmp.speedupCold}x | warm=${cmp.speedupWarm}x | jaccard=${cmp.comparison.textJaccard} | ssim=${cmp.comparison.visualSsim}`,
    );
    migratedRepos.push({
      id: repo.id,
      repoName: repo.repoName,
      repoUrl: repo.repoUrl,
      stars: repo.stars,
      license: repo.license,
      domain: repo.domain,
      originalDeps: repo.originalDeps,
      migratedDeps: repo.migratedDeps,
      linesChanged: repo.linesChanged,
      originalBundleMb: repo.originalBundleMb,
      migratedBundleMb: repo.migratedBundleMb,
      diffSnippet: repo.diffSnippet,
      migrationNotes: repo.migrationNotes,
      benchmark: cmp,
    });
  }

  // 5. AWS Lambda Cost Model across all workloads + 7-way competitor summary
  console.log(
    "\n[5/5] Computing AWS Lambda 1M-PDF cost model & competitor summary...",
  );
  const costModel = buildCostModel([
    ...complexityWorkloads,
    ...migratedRepos.map((r) => r.benchmark),
  ]);
  const competitors = buildCompetitorSummary({
    packageSize,
    coldStarts: cloudResult.coldStarts,
    warmSteadyState: cloudResult.warmSteadyState,
    lambdaTiers: cloudResult.lambdaTiers,
    puppeteerVersion: PUPPETEER_VERSION,
    playwrightVersion: PLAYWRIGHT_VERSION,
  });

  const report: BenchmarkReport = {
    generatedAt: new Date().toISOString(),
    version: String(denoJson.version ?? "0.1.0"),
    environment: {
      os: Deno.build.os,
      arch: Deno.build.arch,
      cpuModel: await detectCpuModel(),
      cpuCores: navigator.hardwareConcurrency,
      denoVersion: Deno.version.deno,
      nodeVersion: await detectNodeVersion(),
      puppeteerVersion: PUPPETEER_VERSION,
      playwrightVersion: PLAYWRIGHT_VERSION,
      chromiumVersion: chromium.version,
      chromiumPath: chromium.path,
      resourceMode: "proc-pss-watchdog",
    },
    currencyRates: CURRENCY_RATES,
    pricingAssumptions: PRICING_ASSUMPTIONS,
    competitors,
    packageSize,
    coldStarts: cloudResult.coldStarts,
    warmSteadyState: cloudResult.warmSteadyState,
    lambdaTiers: cloudResult.lambdaTiers,
    complexityWorkloads,
    migratedRepos,
    costModel,
  };

  const jsonText = JSON.stringify(report, null, 2) + "\n";
  await Deno.writeTextFile(
    join(repoRoot, "benchmarks", "results.json"),
    jsonText,
  );
  await Deno.writeTextFile(
    join(repoRoot, "docs", "data", "results.json"),
    jsonText,
  );

  // Also refresh sitemap.xml <lastmod> if present
  const sitemapPath = join(repoRoot, "docs", "sitemap.xml");
  try {
    const today = report.generatedAt.slice(0, 10);
    const sitemap = await Deno.readTextFile(sitemapPath);
    const updated = sitemap.replace(
      /<lastmod>[^<]+<\/lastmod>/g,
      `<lastmod>${today}</lastmod>`,
    );
    await Deno.writeTextFile(sitemapPath, updated);
  } catch {
    // sitemap may not exist yet on first run
  }

  console.log(
    `\nDone! Wrote benchmarks/results.json and docs/data/results.json (${
      (jsonText.length / 1024).toFixed(1)
    } KB).`,
  );
}

await main();
