// Migrated from dharmeshkanzariya23/puppeteer-pdf-generator (index.js)
// Using skills/migrate-puppeteer-to-lambda-pdf/SKILL.md
// Drop-in Puppeteer replacement preserving headerTemplate (base64 logo),
// footerTemplate (pageNumber/totalPages), addStyleTag(), and multi-page layout.

import puppeteer from "../../../mod.ts";

export async function createPDF({ html, headerTemplate, footerTemplate, path }) {
  const options = {
    format: "A4",
    landscape: false,
    displayHeaderFooter: true,
    headerTemplate,
    footerTemplate,
    margin: {
      top: "150px",
      bottom: "150px",
      left: "20px",
      right: "20px",
    },
    printBackground: true,
    ...(path ? { path } : {}),
  };

  const browser = await puppeteer.launch();
  try {
    const page = await browser.newPage();
    await page.setContent(html, { waitUntil: "networkidle0" });
    await page.addStyleTag({
      content: `
        body {
          margin: 0;
          padding: 0;
          box-sizing: border-box;
        }
        .content {
          margin-top: 60px;
          margin-bottom: 40px;
        }
      `,
    });

    return await page.pdf(options);
  } finally {
    await browser.close();
  }
}
