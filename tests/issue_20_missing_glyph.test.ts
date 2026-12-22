import assert from "node:assert/strict";
import { Buffer } from "node:buffer";
import { inflateSync } from "node:zlib";
import { launch, pdf, type RenderWarning } from "../mod.ts";

const REPRO =
  `<p style="font-family:serif">Check \u2713 star \u2605 CJK \u4e2d</p>`;

async function render(
  html: string,
  pdfa: boolean,
): Promise<{ bytes: Uint8Array; warnings: RenderWarning[] }> {
  const warnings: RenderWarning[] = [];
  const bytes = await pdf(html, {
    format: "A4",
    ...(pdfa ? { metadata: { pdfa: true } } : {}),
    onWarning: (w) => warnings.push(w),
  });
  return { bytes, warnings };
}

/** Inflated content streams that draw text. */
function textStreams(bytes: Uint8Array): string {
  const buf = Buffer.from(bytes);
  let out = "";
  let at = buf.indexOf("stream\n");
  while (at !== -1) {
    const start = at + "stream\n".length;
    const end = buf.indexOf("endstream", start);
    const raw = buf.subarray(start, end);
    let text: string;
    try {
      text = inflateSync(raw).toString("latin1");
    } catch {
      text = raw.toString("latin1");
    }
    if (text.includes("BT") && text.includes(" Tf")) {
      out += text;
    }
    at = buf.indexOf("stream\n", end + "endstream".length);
  }
  return out;
}

function shownGlyphs(bytes: Uint8Array): string[] {
  const shown = textStreams(bytes).replace(/\/ActualText\s*<[^>]*>/g, "");
  const glyphs = [...shown.matchAll(/<([0-9A-Fa-f]+)>/g)]
    .flatMap((m) => m[1].match(/.{4}/g) ?? []);
  assert.ok(glyphs.length > 0, "expected glyphs on the page");
  return glyphs;
}

Deno.test("issue #20: missing characters are reported once with code points and font family", async () => {
  for (const pdfa of [true, false]) {
    const { warnings } = await render(REPRO, pdfa);
    assert.equal(warnings.length, 1);
    assert.equal(warnings[0].code, "missing_glyph");
    assert.match(warnings[0].message, /U\+2713, U\+2605, U\+4E2D/);
    assert.match(warnings[0].message, /font-family: serif/);
  }
});

Deno.test("issue #20: a page without missing characters does not warn", async () => {
  const { warnings } = await render(
    "<p>Check star caf\u00e9</p><p>a\u200db\u200cc\ufe0f d\u00ade \u200ef\ufeff</p><pre>a\tb\nc</pre>",
    true,
  );
  assert.deepEqual(warnings, []);
});

Deno.test("issue #20: warnings do not carry over to later renders", async () => {
  assert.equal((await render(REPRO, false)).warnings.length, 1);
  assert.deepEqual((await render("<p>clean</p>", false)).warnings, []);

  assert.equal((await render(REPRO, false)).warnings.length, 1);
  await assert.rejects(pdf(REPRO, { pageRanges: "99" }));
  assert.deepEqual((await render("<p>clean</p>", false)).warnings, []);
});

Deno.test("issue #20: launch({ onWarning }) receives missing_glyph", async () => {
  const warnings: RenderWarning[] = [];
  const browser = await launch({ onWarning: (w) => warnings.push(w) });
  try {
    const page = await browser.newPage();
    await page.setContent(REPRO);
    await page.pdf();
  } finally {
    await browser.close();
  }
  assert.deepEqual(warnings.map((w) => w.code), ["missing_glyph"]);
});

Deno.test("issue #20: PDF/A output never draws glyph 0 and keeps the original text", async () => {
  const { bytes } = await render(REPRO, true);
  assert.ok(!shownGlyphs(bytes).includes("0000"));
  const content = textStreams(bytes);
  for (const original of ["FEFF2713", "FEFF2605", "FEFF4E2D"]) {
    assert.match(content, new RegExp(`/ActualText\\s*<${original}>`));
  }
});
