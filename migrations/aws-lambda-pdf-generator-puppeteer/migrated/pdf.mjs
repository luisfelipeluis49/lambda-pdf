// Migrated from ARautio/aws-lambda-pdf-generator-puppeteer (pdf.js)
// Using skills/migrate-puppeteer-to-lambda-pdf/SKILL.md
// Removed: chrome-aws-lambda (~65 MB brotli / ~180 MB unpacked) + puppeteer-core
// Added: @pdfs/lambda-pdf (4.17 MB single-file ESM)

import puppeteer from "../../../mod.ts";

/**
 * AWS Lambda handler migrated to @pdfs/lambda-pdf.
 * Drops Chromium launch args, executablePath unpacking, and /tmp font hacks.
 */
export async function pdfHandler(html, options = {}) {
  const browser = await puppeteer.launch();
  try {
    const page = await browser.newPage();
    await page.setContent(html);
    const pdfBytes = await page.pdf({
      format: "A4",
      printBackground: true,
      displayHeaderFooter: true,
      margin: { top: "1.8cm", right: "1cm", bottom: "1cm", left: "1cm" },
      ...options,
    });

    return {
      headers: {
        "Content-type": "application/pdf",
        "content-disposition": "attachment; filename=test.pdf",
      },
      statusCode: 200,
      body: btoa(
        Array.from(pdfBytes, (b) => String.fromCharCode(b)).join(""),
      ),
      isBase64Encoded: true,
      pdfBytes,
    };
  } finally {
    await browser.close();
  }
}
