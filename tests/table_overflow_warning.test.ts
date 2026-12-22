import assert from "node:assert/strict";
import { pdf, type PDFOptions, type RenderWarning } from "../mod.ts";

const REFERENCE = "ABCDEFGHIJKLMNOPQRSTUVWXYZ".repeat(6);
const WIDE =
  `<table><thead><tr><th>Reference</th><th>Total</th></tr></thead><tbody><tr><td>${REFERENCE}</td><td>12.50</td></tr></tbody></table>`;

async function warningsFor(
  html: string,
  options: PDFOptions = {},
): Promise<RenderWarning[]> {
  const warnings: RenderWarning[] = [];
  const bytes = await pdf(html, {
    format: "A4",
    margin: { left: "20mm", right: "20mm" },
    ...options,
    onWarning: (w) => warnings.push(w),
  });
  assert.equal(new TextDecoder().decode(bytes.slice(0, 5)), "%PDF-");
  return warnings;
}

Deno.test("table_overflow: columns cut off at the page edge are reported once", async () => {
  const warnings = await warningsFor(WIDE + WIDE);
  assert.deepEqual(warnings.map((w) => w.code), ["table_overflow"]);
  assert.match(warnings[0].message, /^2 tables are cut off/);
  assert.match(warnings[0].message, /on page 1/);
  assert.match(warnings[0].message, /\d+px wide but only \d+px are visible/);
});

Deno.test("table_overflow: what the message suggests makes the warning go away", async () => {
  assert.equal((await warningsFor(WIDE)).length, 1);
  for (
    const [html, options] of [
      [`<style>td{overflow-wrap:anywhere}</style>${WIDE}`, {}],
      [`<style>table{font-size:5px}</style>${WIDE}`, {}],
      [WIDE, { scale: 0.3 }],
      [WIDE, { format: "A2", landscape: true }],
    ] as [string, PDFOptions][]
  ) {
    assert.deepEqual(await warningsFor(html, options), []);
  }
});
