// Issue #18: only space, tab, LF, CR and FF collapse in CSS; U+00A0 is content.
import { pdf } from "../mod.ts";

function assert(cond: unknown, msg?: string): asserts cond {
  if (!cond) throw new Error(msg ?? "Assertion failed");
}

function assertClose(actual: number, expected: number, msg: string) {
  assert(
    Math.abs(actual - expected) < 0.5,
    `${msg}: got ${actual}, expected ${expected}`,
  );
}

interface Word {
  text: string;
  x: number;
  y: number;
}

async function words(html: string): Promise<(text: string) => Word> {
  const bytes = await pdf(html, { format: "A4" });
  const tmpPath = await Deno.makeTempFile({ suffix: ".pdf" });
  try {
    await Deno.writeFile(tmpPath, bytes);
    const res = await new Deno.Command("pdftotext", {
      args: ["-bbox", tmpPath, "-"],
    }).output();
    assert(res.success, new TextDecoder().decode(res.stderr));
    const xml = new TextDecoder().decode(res.stdout);
    const found = [
      ...xml.matchAll(
        /<word xMin="([0-9.]+)" yMin="([0-9.]+)"[^>]*>([^<]*)<\/word>/g,
      ),
    ].map((m) => ({ text: m[3], x: Number(m[1]), y: Number(m[2]) }));
    return (text) => {
      const w = found.find((f) => f.text === text);
      assert(w, `"${text}" not found in ${JSON.stringify(found)}`);
      return w;
    };
  } finally {
    await Deno.remove(tmpPath).catch(() => {});
  }
}

const p = (content: string) => `<p style="margin:0">${content}</p>`;

/** Distance between the lines before and after `middle`, in points. */
async function gapAround(middle: string): Promise<number> {
  const word = await words(`${p("Before")}${middle}${p("After")}`);
  return word("After").y - word("Before").y;
}

Deno.test("issue #18: <p>&nbsp;</p> is one line tall", async () => {
  const oneLine = await gapAround("");
  assert(oneLine > 5, `line height ${oneLine}`);
  assertClose(await gapAround(p("&nbsp;")), 2 * oneLine, "nbsp paragraph");
  assertClose(await gapAround(p("X")), 2 * oneLine, "text paragraph");
});

Deno.test("issue #18: collapsible whitespace adds no height", async () => {
  const oneLine = await gapAround("");
  assertClose(await gapAround(p(" ")), oneLine, "<p> </p>");
  assertClose(await gapAround(p("\n\t ")), oneLine, "newline and tab");
  assertClose(await gapAround(" \n\t "), oneLine, "space between blocks");
});

Deno.test("issue #18: the reported repro leaves two blank lines", async () => {
  const word = await words(
    `<p style="margin:0">Before</p><p style="margin:0">&nbsp;</p><p style="margin:0">&nbsp;</p><p style="margin:0">After two blank lines</p>`,
  );
  const oneLine = await gapAround("");
  assertClose(word("After").y - word("Before").y, 3 * oneLine, "nbsp lines");
  assertClose(
    word("After").y - word("Before").y,
    await gapAround(p("<br>") + p("<br>")),
    "same as <br> paragraphs",
  );
});

Deno.test("issue #18: <td>&nbsp;</td> keeps its row open", async () => {
  const rowGap = async (cell: string) => {
    const word = await words(
      `<table style="border-collapse:collapse">${
        ["Top", cell, "Bottom"]
          .map((c) => `<tr><td style="padding:0">${c}</td></tr>`).join("")
      }</table>`,
    );
    return word("Bottom").y - word("Top").y;
  };
  const withText = await rowGap("X");
  assertClose(await rowGap("&nbsp;"), withText, "nbsp row");
  assertClose(await rowGap(" "), withText / 2, "row with a plain space");
});

Deno.test("issue #18: nbsp padding counts towards the cell width", async () => {
  const row = (cell: string) =>
    words(
      `<table style="border-collapse:collapse"><tr><td style="padding:0">${cell}</td><td style="padding:0 0 0 20px">Next</td></tr></table>`,
    );
  const plain = await row("Pad");
  const padded = await row("&nbsp;".repeat(10) + "Pad");
  const indent = padded("Pad").x - plain("Pad").x;
  assert(indent > 20, `nbsp indent ${indent}`);
  assertClose(padded("Pad").y, plain("Pad").y, "padded cell stays on one line");
  assert(
    padded("Next").x - plain("Next").x > indent - 1,
    `next column moved from ${plain("Next").x} to ${padded("Next").x}`,
  );
});

Deno.test("issue #18: leading nbsp indents SVG text", async () => {
  const svg = (text: string) =>
    words(
      `<svg width="300" height="40"><text x="0" y="20">${text}</text></svg>`,
    );
  const plain = await svg(" Svg ");
  const indented = await svg("&nbsp;&nbsp;&nbsp;Svg");
  assert(
    indented("Svg").x > plain("Svg").x + 5,
    `${indented("Svg").x} vs ${plain("Svg").x}`,
  );
});
