#!/usr/bin/env -S deno run -A
/**
 * AWS Lambda `arm64` benchmark runner for `@pdfs/lambda-pdf`.
 *
 * Modes:
 *   1. Local Node.js verification (`--local`):
 *      Spawns fresh Node.js processes invoking `benchmarks/cloud/aws-lambda/handler.mjs`
 *      across Tiers 1, 2, 4, and 6 (cold start + warm loop) and writes a structured
 *      JSON report.
 *
 *   2. Live AWS Lambda (`--region <your-project-region> --stack-name lambda-pdf-bench --runs 10`):
 *      Invokes the deployed 128 MB, 256 MB, and 512 MB `arm64` Lambda functions via
 *      `aws lambda invoke --log-type Tail`, decodes the base64 CloudWatch `LogResult`,
 *      and parses real `REPORT RequestId:` telemetry into p50/p95/cold/warm/memory JSON.
 */

import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { computeLatencyStats, round2 } from "../../lib/stats.ts";

export type BenchmarkTier = "tier1" | "tier2" | "tier4" | "tier6";

const DEFAULT_TIERS: readonly BenchmarkTier[] = [
  "tier1",
  "tier2",
  "tier4",
  "tier6",
];

/**
 * Structured metrics extracted from an AWS Lambda CloudWatch `REPORT` log line.
 */
export interface CloudWatchReportMetrics {
  readonly requestId: string;
  readonly durationMs: number;
  readonly billedDurationMs: number;
  readonly memorySizeMb: number;
  readonly maxMemoryUsedMb: number;
  readonly initDurationMs: number | null;
  readonly cold: boolean;
}

/**
 * Result returned by `benchmarks/cloud/aws-lambda/handler.mjs`.
 */
export interface HandlerInvocationResult {
  readonly ok: boolean;
  readonly cold: boolean;
  readonly invocations: number;
  readonly tier: string;
  readonly renderMs: number;
  readonly moduleLoadMs: number;
  readonly pdfBytes: number;
  readonly validPdf: boolean;
  readonly rssMb: number;
  readonly heapUsedMb: number;
  readonly memoryLimitMb: number | null;
  readonly arch: string;
  readonly nodeVersion: string;
  readonly source: string;
  readonly requestId: string | null;
}

const REPORT_LINE_RE = /REPORT\s+RequestId:\s+([^\s\t]+)[^\n]*/;
const DURATION_RE = /(?:^|[\s\t])Duration:\s+([\d.]+)\s+ms/;
const BILLED_DURATION_RE = /Billed Duration:\s+([\d.]+)\s+ms/;
const MEMORY_SIZE_RE = /Memory Size:\s+(\d+)\s+MB/;
const MAX_MEMORY_USED_RE = /Max Memory Used:\s+(\d+)\s+MB/;
const INIT_DURATION_RE = /Init Duration:\s+([\d.]+)\s+ms/;

/**
 * Parses an AWS Lambda CloudWatch `REPORT RequestId: ...` log payload (single line
 * or full decoded `--log-type Tail` output) into structured billing, latency,
 * cold-start, and memory metrics.
 *
 * Returns `null` if no valid `REPORT` line is present.
 */
export function parseCloudWatchReportLine(
  logText: string,
): CloudWatchReportMetrics | null {
  const lineMatch = REPORT_LINE_RE.exec(logText);
  if (!lineMatch) {
    return null;
  }

  const reportLine = lineMatch[0];
  const requestId = lineMatch[1];

  const durationMatch = DURATION_RE.exec(reportLine);
  const billedMatch = BILLED_DURATION_RE.exec(reportLine);
  const memSizeMatch = MEMORY_SIZE_RE.exec(reportLine);
  const maxMemMatch = MAX_MEMORY_USED_RE.exec(reportLine);
  const initMatch = INIT_DURATION_RE.exec(reportLine);

  if (!durationMatch || !billedMatch || !memSizeMatch || !maxMemMatch) {
    return null;
  }

  const initDurationMs = initMatch ? round2(Number(initMatch[1])) : null;
  return {
    requestId,
    durationMs: round2(Number(durationMatch[1])),
    billedDurationMs: round2(Number(billedMatch[1])),
    memorySizeMb: Number.parseInt(memSizeMatch[1], 10),
    maxMemoryUsedMb: Number.parseInt(maxMemMatch[1], 10),
    initDurationMs,
    cold: initDurationMs !== null,
  };
}

interface ParsedArgs {
  readonly local: boolean;
  readonly region: string | null;
  readonly stackName: string;
  readonly runs: number;
  readonly coldRuns: number;
  readonly tiers: BenchmarkTier[];
  readonly outPath: string | null;
}

function parseTiers(raw: string): BenchmarkTier[] {
  const valid = new Set<string>(DEFAULT_TIERS);
  const parsed = raw
    .split(",")
    .map((s) => s.trim())
    .filter((s) => s.length > 0);
  if (parsed.length === 0) {
    return [...DEFAULT_TIERS];
  }
  for (const t of parsed) {
    if (!valid.has(t)) {
      throw new Error(
        `Unknown tier "${t}". Expected one of: ${DEFAULT_TIERS.join(", ")}.`,
      );
    }
  }
  return parsed as BenchmarkTier[];
}

function parseCliArgs(argv: readonly string[]): ParsedArgs {
  let local = false;
  let region = Deno.env.get("AWS_REGION") ?? null;
  let stackName = "lambda-pdf-bench";
  let runs: number | null = null;
  let coldRuns = 2;
  let tiers: BenchmarkTier[] = [...DEFAULT_TIERS];
  let outPath: string | null = null;

  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--local") {
      local = true;
    } else if (arg === "--region" && argv[i + 1]) {
      region = argv[++i];
    } else if (arg === "--stack-name" && argv[i + 1]) {
      stackName = argv[++i];
    } else if (arg === "--runs" && argv[i + 1]) {
      runs = Number.parseInt(argv[++i], 10);
    } else if (arg === "--cold-runs" && argv[i + 1]) {
      coldRuns = Number.parseInt(argv[++i], 10);
    } else if (arg === "--tiers" && argv[i + 1]) {
      tiers = parseTiers(argv[++i]);
    } else if (arg === "--out" && argv[i + 1]) {
      outPath = argv[++i];
    } else if (arg === "--help" || arg === "-h") {
      console.log(
        `Usage:
  deno run -A benchmarks/cloud/aws-lambda/run_aws_bench.ts --local [--runs 5] [--cold-runs 2] [--out <path>]
  deno run -A benchmarks/cloud/aws-lambda/run_aws_bench.ts --region <your-project-region> [--stack-name lambda-pdf-bench] [--runs 10] [--out <path>]

Note: Always pass your project's selected AWS Region (AWS Settings > View all projects > Overview > Additional Info > Region, or ~/.aws/config).`,
      );
      Deno.exit(0);
    } else {
      throw new Error(`Unknown argument: ${arg}`);
    }
  }

  return {
    local,
    region: region && region.trim().length > 0 ? region.trim() : null,
    stackName,
    runs: runs && Number.isFinite(runs) && runs > 0 ? runs : (local ? 5 : 10),
    coldRuns: Number.isFinite(coldRuns) && coldRuns > 0 ? coldRuns : 2,
    tiers,
    outPath,
  };
}

async function runCommand(
  cmd: string[],
  env?: Record<string, string>,
): Promise<{ stdout: string; stderr: string }> {
  const proc = new Deno.Command(cmd[0], {
    args: cmd.slice(1),
    stdout: "piped",
    stderr: "piped",
    env,
  });
  const out = await proc.output();
  const stdout = new TextDecoder().decode(out.stdout);
  const stderr = new TextDecoder().decode(out.stderr);
  if (!out.success) {
    throw new Error(
      `Command failed (exit ${out.code}): ${cmd.join(" ")}\n${
        stderr || stdout
      }`,
    );
  }
  return { stdout, stderr };
}

async function runLocalHandlerBatch(
  handlerUrl: string,
  tier: BenchmarkTier,
  warmRuns: number,
): Promise<HandlerInvocationResult[]> {
  const script = `
import { handler } from ${JSON.stringify(handlerUrl)};
const results = [];
const total = ${1 + warmRuns};
for (let i = 0; i < total; i++) {
  const res = await handler({ tier: ${
    JSON.stringify(tier)
  } }, { awsRequestId: "local-" + ${JSON.stringify(tier)} + "-" + i });
  results.push(res);
}
console.log(JSON.stringify(results));
`;
  const { stdout } = await runCommand([
    "node",
    "--input-type=module",
    "-e",
    script,
  ]);
  const lines = stdout.trim().split("\n").map((l) => l.trim()).filter(Boolean);
  const lastLine = lines[lines.length - 1];
  return JSON.parse(lastLine) as HandlerInvocationResult[];
}

async function runLocalBenchmark(args: ParsedArgs): Promise<void> {
  const here = dirname(fileURLToPath(import.meta.url));
  const handlerPath = join(here, "handler.mjs");
  const handlerUrl = new URL("./handler.mjs", import.meta.url).href;
  const repoRoot = join(here, "..", "..", "..");
  const outPath = args.outPath ??
    join(repoRoot, "benchmarks", ".tmp", "aws-lambda-local.json");

  console.log("=== AWS Lambda Handler Local Node.js Benchmark ===");
  console.log(
    `  Handler: ${handlerPath}\n  Tiers: ${
      args.tiers.join(", ")
    } | Cold runs/tier: ${args.coldRuns} | Warm runs/tier: ${args.runs}`,
  );

  const tierReports: Record<string, unknown> = {};
  let nodeVersion = "";
  let arch = "";
  let source = "";

  for (const tier of args.tiers) {
    const coldRenderSamples: number[] = [];
    const coldTotalSamples: number[] = [];
    const moduleLoadSamples: number[] = [];
    const warmRenderSamples: number[] = [];
    let maxRssMb = 0;
    let maxHeapUsedMb = 0;
    let pdfBytes = 0;

    for (let c = 0; c < args.coldRuns; c++) {
      // Only run the full warm loop on the first fresh container; subsequent containers measure fresh cold starts.
      const warmCount = c === 0 ? args.runs : 0;
      const batch = await runLocalHandlerBatch(handlerUrl, tier, warmCount);

      for (const item of batch) {
        if (!item.ok || !item.validPdf) {
          throw new Error(
            `Invalid PDF result for ${tier}: ${JSON.stringify(item)}`,
          );
        }
        nodeVersion = item.nodeVersion;
        arch = item.arch;
        source = item.source;
        pdfBytes = item.pdfBytes;
        maxRssMb = Math.max(maxRssMb, item.rssMb);
        maxHeapUsedMb = Math.max(maxHeapUsedMb, item.heapUsedMb);

        if (item.cold) {
          coldRenderSamples.push(item.renderMs);
          moduleLoadSamples.push(item.moduleLoadMs);
          coldTotalSamples.push(round2(item.moduleLoadMs + item.renderMs));
        } else {
          warmRenderSamples.push(item.renderMs);
        }
      }
    }

    const coldStats = computeLatencyStats(coldTotalSamples);
    const coldRenderStats = computeLatencyStats(coldRenderSamples);
    const warmStats = computeLatencyStats(warmRenderSamples);

    tierReports[tier] = {
      pdfBytes,
      coldTotalMs: coldStats,
      coldFirstRenderMs: coldRenderStats,
      avgModuleLoadMs: round2(
        moduleLoadSamples.reduce((a, b) => a + b, 0) /
          Math.max(1, moduleLoadSamples.length),
      ),
      warmRenderMs: warmStats,
      peakRssMb: round2(maxRssMb),
      peakHeapUsedMb: round2(maxHeapUsedMb),
    };

    console.log(
      `  [${tier}] cold=${coldStats.p50Ms} ms (load=${
        round2(
          moduleLoadSamples.reduce((a, b) => a + b, 0) /
            Math.max(1, moduleLoadSamples.length),
        )
      } ms + render=${coldRenderStats.p50Ms} ms) | warm p50=${warmStats.p50Ms} ms p95=${warmStats.p95Ms} ms | rss=${
        round2(maxRssMb)
      } MB | pdf=${(pdfBytes / 1024).toFixed(1)} KB`,
    );
  }

  const report = {
    mode: "local",
    timestamp: new Date().toISOString(),
    runtime: `Node.js ${nodeVersion} (${arch})`,
    packageSource: source,
    coldRunsPerTier: args.coldRuns,
    warmRunsPerTier: args.runs,
    tiers: tierReports,
  };

  await Deno.mkdir(dirname(outPath), { recursive: true });
  await Deno.writeTextFile(outPath, `${JSON.stringify(report, null, 2)}\n`);
  console.log(`\nLocal AWS Lambda benchmark report written to ${outPath}`);
}

interface StackFunctionTarget {
  readonly memoryMb: number;
  readonly functionName: string;
}

async function discoverStackFunctions(
  region: string,
  stackName: string,
): Promise<StackFunctionTarget[]> {
  const { stdout } = await runCommand([
    "aws",
    "cloudformation",
    "describe-stacks",
    "--region",
    region,
    "--stack-name",
    stackName,
    "--output",
    "json",
  ]);
  const parsed = JSON.parse(stdout) as {
    Stacks?: Array<{
      Outputs?: Array<{ OutputKey?: string; OutputValue?: string }>;
    }>;
  };
  const outputs = parsed.Stacks?.[0]?.Outputs ?? [];
  const byKey = new Map<string, string>();
  for (const o of outputs) {
    if (o.OutputKey && o.OutputValue) {
      byKey.set(o.OutputKey, o.OutputValue);
    }
  }

  const targets: StackFunctionTarget[] = [];
  const specs: Array<[number, string]> = [
    [128, "Bench128FunctionName"],
    [256, "Bench256FunctionName"],
    [512, "Bench512FunctionName"],
  ];
  for (const [memoryMb, key] of specs) {
    const fnName = byKey.get(key);
    if (!fnName) {
      throw new Error(
        `CloudFormation stack "${stackName}" in region "${region}" is missing output "${key}".`,
      );
    }
    targets.push({ memoryMb, functionName: fnName });
  }
  return targets;
}

function decodeBase64Utf8(b64: string): string {
  const bin = atob(b64);
  const bytes = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) {
    bytes[i] = bin.charCodeAt(i);
  }
  return new TextDecoder().decode(bytes);
}

async function invokeAwsLambda(
  region: string,
  functionName: string,
  tier: BenchmarkTier,
  tmpOutFile: string,
): Promise<{
  payload: HandlerInvocationResult;
  report: CloudWatchReportMetrics;
}> {
  const { stdout } = await runCommand([
    "aws",
    "lambda",
    "invoke",
    "--region",
    region,
    "--function-name",
    functionName,
    "--cli-binary-format",
    "raw-in-base64-out",
    "--log-type",
    "Tail",
    "--payload",
    JSON.stringify({ tier }),
    tmpOutFile,
  ]);

  const meta = JSON.parse(stdout) as {
    StatusCode?: number;
    FunctionError?: string;
    LogResult?: string;
  };
  const bodyText = await Deno.readTextFile(tmpOutFile);

  if (meta.FunctionError) {
    throw new Error(
      `Lambda ${functionName} (${tier}) returned ${meta.FunctionError}: ${bodyText}`,
    );
  }
  const payload = JSON.parse(bodyText) as HandlerInvocationResult;
  if (!payload.ok || !payload.validPdf) {
    throw new Error(
      `Lambda ${functionName} (${tier}) returned invalid PDF payload: ${bodyText}`,
    );
  }

  const logText = meta.LogResult ? decodeBase64Utf8(meta.LogResult) : "";
  const report = parseCloudWatchReportLine(logText);
  if (!report) {
    throw new Error(
      `Could not parse CloudWatch REPORT line for ${functionName}:\n${logText}`,
    );
  }

  return { payload, report };
}

async function runLiveAwsBenchmark(args: ParsedArgs): Promise<void> {
  if (!args.region) {
    throw new Error(
      "Missing AWS Region. Pass `--region <your-project-region>` or set `AWS_REGION`.\n" +
        "Confirm your project's selected Region in AWS Settings > View all projects > Overview > Additional Info > Region (or check ~/.aws/config).",
    );
  }

  const here = dirname(fileURLToPath(import.meta.url));
  const repoRoot = join(here, "..", "..", "..");
  const outPath = args.outPath ??
    join(repoRoot, "benchmarks", ".tmp", "aws-lambda-live.json");

  console.log("=== Live AWS Lambda arm64 Benchmark ===");
  console.log(
    `  Region: ${args.region} | Stack: ${args.stackName} | Runs/tier: ${args.runs}`,
  );

  const targets = await discoverStackFunctions(args.region, args.stackName);
  const tmpDir = await Deno.makeTempDir({ prefix: "lambda-pdf-aws-bench-" });
  const tmpOutFile = join(tmpDir, "invoke-response.json");

  try {
    const memoryResults: Record<string, unknown> = {};

    for (const target of targets) {
      console.log(
        `\n--- ${target.memoryMb} MB arm64 (${target.functionName}) ---`,
      );
      const tierSummaries: Record<string, unknown> = {};

      for (const tier of args.tiers) {
        const coldDurations: number[] = [];
        const coldInitDurations: number[] = [];
        const coldBilledDurations: number[] = [];
        const warmDurations: number[] = [];
        const warmRenderDurations: number[] = [];
        const warmBilledDurations: number[] = [];
        let maxMemoryUsedMb = 0;
        let pdfBytes = 0;

        for (let i = 0; i < args.runs; i++) {
          const { payload, report } = await invokeAwsLambda(
            args.region,
            target.functionName,
            tier,
            tmpOutFile,
          );
          pdfBytes = payload.pdfBytes;
          maxMemoryUsedMb = Math.max(maxMemoryUsedMb, report.maxMemoryUsedMb);

          if (report.cold || payload.cold) {
            coldDurations.push(report.durationMs);
            coldBilledDurations.push(report.billedDurationMs);
            if (report.initDurationMs !== null) {
              coldInitDurations.push(report.initDurationMs);
            }
          } else {
            warmDurations.push(report.durationMs);
            warmRenderDurations.push(payload.renderMs);
            warmBilledDurations.push(report.billedDurationMs);
          }
        }

        const coldDurationStats = computeLatencyStats(coldDurations);
        const coldInitStats = computeLatencyStats(coldInitDurations);
        const warmDurationStats = computeLatencyStats(warmDurations);
        const warmRenderStats = computeLatencyStats(warmRenderDurations);

        tierSummaries[tier] = {
          pdfBytes,
          memorySizeMb: target.memoryMb,
          maxMemoryUsedMb,
          coldSamples: coldDurations.length,
          coldInitMs: coldInitStats,
          coldDurationMs: coldDurationStats,
          coldBilledMs: computeLatencyStats(coldBilledDurations),
          warmSamples: warmDurations.length,
          warmDurationMs: warmDurationStats,
          warmRenderMs: warmRenderStats,
          warmBilledMs: computeLatencyStats(warmBilledDurations),
        };

        console.log(
          `  [${tier}] coldInit=${coldInitStats.p50Ms} ms coldDur=${coldDurationStats.p50Ms} ms | warmDur p50=${warmDurationStats.p50Ms} ms p95=${warmDurationStats.p95Ms} ms | maxMem=${maxMemoryUsedMb}/${target.memoryMb} MB | pdf=${
            (pdfBytes / 1024).toFixed(1)
          } KB`,
        );
      }

      memoryResults[`${target.memoryMb}MB`] = {
        functionName: target.functionName,
        memorySizeMb: target.memoryMb,
        tiers: tierSummaries,
      };
    }

    const report = {
      mode: "aws-live",
      timestamp: new Date().toISOString(),
      region: args.region,
      stackName: args.stackName,
      architecture: "arm64",
      runtime: "nodejs20.x",
      runsPerTier: args.runs,
      memoryTiers: memoryResults,
    };

    await Deno.mkdir(dirname(outPath), { recursive: true });
    await Deno.writeTextFile(outPath, `${JSON.stringify(report, null, 2)}\n`);
    console.log(`\nLive AWS Lambda benchmark report written to ${outPath}`);
  } finally {
    await Deno.remove(tmpDir, { recursive: true }).catch(() => {});
  }
}

if (import.meta.main) {
  const args = parseCliArgs(Deno.args);
  if (args.local) {
    await runLocalBenchmark(args);
  } else {
    await runLiveAwsBenchmark(args);
  }
}
