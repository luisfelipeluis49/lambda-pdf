// Migrated from hardeeksharma/html-to-pdf-puppeteer (index.js)
// Using skills/migrate-puppeteer-to-lambda-pdf/SKILL.md
// Option B: Idiomatic functional serverless API (replaces puppeteer launch/newPage/setContent/pdf/close)

import { pdf } from "../../../mod.ts";

export async function generatePdf(html, outputPath) {
  const options = outputPath
    ? { path: outputPath, format: "A4" }
    : { format: "A4" };
  return await pdf(html, options);
}
