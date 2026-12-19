import assert from "node:assert/strict";
import { parseCloudWatchReportLine } from "../benchmarks/cloud/aws-lambda/run_aws_bench.ts";
import type { HandlerInvocationResult } from "../benchmarks/cloud/aws-lambda/run_aws_bench.ts";

Deno.test("parseCloudWatchReportLine: parses cold-start CloudWatch REPORT log with Init Duration", () => {
  const coldLog = [
    "INIT_START Runtime Version: nodejs:20.v42\tRuntime Version ARN: arn:aws:lambda:eu-west-1::runtime:1234",
    "START RequestId: a1b2c3d4-5678-90ab-cdef-1234567890ab Version: $LATEST",
    "END RequestId: a1b2c3d4-5678-90ab-cdef-1234567890ab",
    "REPORT RequestId: a1b2c3d4-5678-90ab-cdef-1234567890ab\tDuration: 245.12 ms\tBilled Duration: 412 ms\tMemory Size: 256 MB\tMax Memory Used: 92 MB\tInit Duration: 166.45 ms\t",
  ].join("\n");

  const metrics = parseCloudWatchReportLine(coldLog);
  assert.ok(metrics !== null, "Expected parsed CloudWatch metrics");
  assert.equal(metrics.requestId, "a1b2c3d4-5678-90ab-cdef-1234567890ab");
  assert.equal(metrics.durationMs, 245.12);
  assert.equal(metrics.billedDurationMs, 412);
  assert.equal(metrics.memorySizeMb, 256);
  assert.equal(metrics.maxMemoryUsedMb, 92);
  assert.equal(metrics.initDurationMs, 166.45);
  assert.equal(metrics.cold, true);
});

Deno.test("parseCloudWatchReportLine: parses warm CloudWatch REPORT log without Init Duration", () => {
  const warmLog = [
    "START RequestId: f9e8d7c6-1234-5678-90ab-abcdef123456 Version: $LATEST",
    "END RequestId: f9e8d7c6-1234-5678-90ab-abcdef123456",
    "REPORT RequestId: f9e8d7c6-1234-5678-90ab-abcdef123456\tDuration: 28.47 ms\tBilled Duration: 29 ms\tMemory Size: 128 MB\tMax Memory Used: 89 MB\t",
  ].join("\n");

  const metrics = parseCloudWatchReportLine(warmLog);
  assert.ok(metrics !== null, "Expected parsed CloudWatch metrics");
  assert.equal(metrics.requestId, "f9e8d7c6-1234-5678-90ab-abcdef123456");
  assert.equal(metrics.durationMs, 28.47);
  assert.equal(metrics.billedDurationMs, 29);
  assert.equal(metrics.memorySizeMb, 128);
  assert.equal(metrics.maxMemoryUsedMb, 89);
  assert.equal(metrics.initDurationMs, null);
  assert.equal(metrics.cold, false);
});

Deno.test("parseCloudWatchReportLine: returns null when REPORT line is absent", () => {
  assert.equal(parseCloudWatchReportLine("START RequestId: abc\nEND"), null);
  assert.equal(parseCloudWatchReportLine(""), null);
});

Deno.test("AWS Lambda handler.mjs: renders valid PDF in Node.js (cold + warm + custom HTML)", async () => {
  const handlerUrl = new URL(
    "../benchmarks/cloud/aws-lambda/handler.mjs",
    import.meta.url,
  ).href;

  const nodeScript = `
import { handler } from ${JSON.stringify(handlerUrl)};
const cold = await handler({ tier: "tier2" }, { awsRequestId: "req-cold-1" });
const warm = await handler({ tier: "tier2" }, { awsRequestId: "req-warm-2" });
const custom = await handler(
  {
    html: "<h1>Custom Lambda PDF</h1><p>Direct event HTML payload.</p>",
    options: { format: "Letter", printBackground: true },
  },
  { awsRequestId: "req-custom-3" },
);
console.log(JSON.stringify({ cold, warm, custom }));
`;

  const proc = new Deno.Command("node", {
    args: ["--input-type=module", "-e", nodeScript],
    stdout: "piped",
    stderr: "piped",
  });
  const out = await proc.output();
  const stdout = new TextDecoder().decode(out.stdout);
  const stderr = new TextDecoder().decode(out.stderr);
  assert.equal(
    out.code,
    0,
    `Node.js Lambda handler invocation failed:\nstdout: ${stdout}\nstderr: ${stderr}`,
  );

  const lines = stdout.trim().split("\n").filter(Boolean);
  const parsed = JSON.parse(lines[lines.length - 1]) as {
    cold: HandlerInvocationResult;
    warm: HandlerInvocationResult;
    custom: HandlerInvocationResult;
  };

  assert.equal(parsed.cold.ok, true);
  assert.equal(parsed.cold.cold, true);
  assert.equal(parsed.cold.invocations, 1);
  assert.equal(parsed.cold.tier, "tier2");
  assert.equal(parsed.cold.validPdf, true);
  assert.ok(
    parsed.cold.pdfBytes > 2000,
    `Expected cold PDF > 2000 bytes, got ${parsed.cold.pdfBytes}`,
  );
  assert.ok(
    parsed.cold.renderMs > 0,
    `Expected cold renderMs > 0, got ${parsed.cold.renderMs}`,
  );
  assert.ok(parsed.cold.rssMb > 0, "Expected rssMb > 0");
  assert.ok(parsed.cold.heapUsedMb > 0, "Expected heapUsedMb > 0");
  assert.equal(parsed.cold.requestId, "req-cold-1");

  assert.equal(parsed.warm.ok, true);
  assert.equal(parsed.warm.cold, false);
  assert.equal(parsed.warm.invocations, 2);
  assert.equal(parsed.warm.validPdf, true);
  assert.ok(parsed.warm.pdfBytes > 2000);
  assert.ok(parsed.warm.renderMs > 0);
  assert.equal(parsed.warm.moduleLoadMs, 0);

  assert.equal(parsed.custom.ok, true);
  assert.equal(parsed.custom.cold, false);
  assert.equal(parsed.custom.tier, "custom");
  assert.equal(parsed.custom.validPdf, true);
  assert.ok(parsed.custom.pdfBytes > 1000);
});
