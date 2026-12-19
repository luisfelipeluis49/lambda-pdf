// Migrated from chuongtrh/html_to_pdf (index.js)
// Using skills/migrate-puppeteer-to-lambda-pdf/SKILL.md
// Removed: puppeteer (~280 MB Chromium) -> Added: @pdfs/lambda-pdf (4.17 MB ESM)

import puppeteer from "../../../mod.ts";

export async function html_to_pdf({ html, options }) {
  const finalHtml = encodeURIComponent(html);

  const browser = await puppeteer.launch();
  try {
    const page = await browser.newPage();
    await page.goto(`data:text/html;charset=UTF-8,${finalHtml}`, {
      waitUntil: "networkidle0",
    });

    const pdfBuffer = await page.pdf(options);
    return pdfBuffer;
  } finally {
    await browser.close();
  }
}
