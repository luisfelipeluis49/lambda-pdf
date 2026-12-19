# AWS Lambda `arm64` Benchmark Harness (`@pdfs/lambda-pdf`)

Deployable AWS SAM harness for measuring real AWS Lambda `arm64` (Graviton2,
Node.js 20.x) cold starts, warm steady-state latency, billed duration, and
CloudWatch `Max Memory Used` across **128 MB**, **256 MB**, and **512 MB**
memory configurations.

> **Region requirement:** Never hardcode a Region. Always deploy into your
> project's selected AWS Region. Confirm your selected Region in **AWS Settings
>
>> View all projects > Overview > Additional Info > Region** (or inspect
>> `~/.aws/config`). This stack deploys Regional Lambda functions only (no
>> `Lambda@Edge`, no CloudFormation StackSets, and no cross-Region resources).

## 1. Local Verification (No AWS Deployment Required)

Verify the exact `handler.mjs` across fresh Node.js processes and warm
invocations for Tiers 1, 2, 4, and 6 locally:

```sh
deno task build:npm
deno run -A benchmarks/cloud/aws-lambda/run_aws_bench.ts --local
```

This writes a structured JSON report to `benchmarks/.tmp/aws-lambda-local.json`
(override with `--out <path>`).

## 2. Deploy to AWS Lambda (`arm64`)

Ensure the AWS CLI and AWS SAM CLI are configured for your project's selected
Region:

```sh
cd benchmarks/cloud/aws-lambda
sam build
sam deploy \
  --region <your-project-region> \
  --stack-name lambda-pdf-bench \
  --capabilities CAPABILITY_IAM \
  --resolve-s3
```

This creates three Node.js 20.x `arm64` Lambda functions:

- `LambdaPdfBench128` (128 MB, 30 s timeout)
- `LambdaPdfBench256` (256 MB, 30 s timeout)
- `LambdaPdfBench512` (512 MB, 30 s timeout)

## 3. Run Live CloudWatch Benchmarks

From the repository root, invoke all three deployed functions with
`--log-type Tail` and parse real CloudWatch `REPORT` lines (`Duration`,
`Billed Duration`, `Memory Size`, `Max Memory Used`, `Init Duration`):

```sh
deno run -A benchmarks/cloud/aws-lambda/run_aws_bench.ts \
  --region <your-project-region> \
  --stack-name lambda-pdf-bench \
  --runs 10 \
  --out benchmarks/.tmp/aws-lambda-live.json
```

Optional flags:

- `--tiers tier1,tier2,tier4,tier6` — subset of benchmark fixtures
- `--runs <n>` — invocations per function per tier (default `10` live, `5`
  local)

## 4. Clean Up Resources

Delete the benchmark stack immediately after collecting measurements to avoid
ongoing storage or invocation charges:

```sh
sam delete \
  --region <your-project-region> \
  --stack-name lambda-pdf-bench
```
