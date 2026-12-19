# Real-World Public Puppeteer Repository Migrations

This directory contains **4 real public GitHub repositories** that use Puppeteer / `chrome-aws-lambda` for HTML-to-PDF generation, cloned verbatim alongside their `@pdfs/lambda-pdf` migrations performed with [`skills/migrate-puppeteer-to-lambda-pdf/SKILL.md`](../skills/migrate-puppeteer-to-lambda-pdf/SKILL.md).

## Migrated Repositories

| Directory | Upstream Repo | License | Domain | Original Deps Removed | Lines Changed |
|---|---|---|---|---|---|
| [`aws-lambda-pdf-generator-puppeteer/`](./aws-lambda-pdf-generator-puppeteer/) | [ARautio/aws-lambda-pdf-generator-puppeteer](https://github.com/ARautio/aws-lambda-pdf-generator-puppeteer) (★57) | ISC | AWS Lambda Pug Monthly Sales Report | `chrome-aws-lambda`, `puppeteer-core` | 9 |
| [`html_to_pdf/`](./html_to_pdf/) | [chuongtrh/html_to_pdf](https://github.com/chuongtrh/html_to_pdf) (★119) | MIT | Handlebars Invoice + Rotated `PAID` Watermark | `puppeteer` | 6 |
| [`html-to-pdf-puppeteer/`](./html-to-pdf-puppeteer/) | [hardeeksharma/html-to-pdf-puppeteer](https://github.com/hardeeksharma/html-to-pdf-puppeteer) (★26) | ISC | Sparksuite Nested-Table Invoice | `puppeteer` | 7 |
| [`puppeteer-pdf-generator/`](./puppeteer-pdf-generator/) | [dharmeshkanzariya23/puppeteer-pdf-generator](https://github.com/dharmeshkanzariya23/puppeteer-pdf-generator) | ISC | Multi-Page Customer Report w/ Base64 Logo Header, Footer & Table | `puppeteer` | 5 |

Each repository directory keeps the original upstream source untouched and adds:
- `migrated/` — Drop-in or functional `@pdfs/lambda-pdf` implementation + updated `package.json`
- `migration.diff` — Unified `diff -u` between upstream Puppeteer code and migrated `@pdfs/lambda-pdf` code

## Running Side-by-Side Comparisons

Run `deno task bench` from the repository root to render all 4 migrated repositories (plus the 6 complexity tiers) through **both** `@pdfs/lambda-pdf` and real **Headless Chromium** (`Page.printToPDF` via CDP), measuring cold start, warm latency, peak PSS memory, text Jaccard/Levenshtein similarity, 8x8 visual SSIM, and side-by-side PNG previews.
