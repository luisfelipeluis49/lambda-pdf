import { pdf } from "../mod.ts";

function assert(cond: unknown, msg?: string): asserts cond {
  if (!cond) throw new Error(msg ?? "Assertion failed");
}

interface Word {
  text: string;
  xMin: number;
  xMax: number;
  yMin: number;
}

const PT_PER_MM = 72 / 25.4;
const LEFT = 20 * PT_PER_MM;
const RIGHT = 190 * PT_PER_MM;
/** Rounding of `pdftotext -bbox` coordinates and of the page size. */
const EPS = 0.5;

/** Renders a body on A4 with 20 mm margins and returns its words in document order. */
async function renderWords(body: string): Promise<Word[]> {
  const bytes = await pdf(
    `<!doctype html><html><head><style>
      body { margin: 0; font-family: serif; font-size: 14px; }
      table { width: 100%; border-collapse: collapse; }
      td { border: 1px solid #999; }
      .nowrap { white-space: nowrap; }
    </style></head><body>${body}</body></html>`,
    {
      format: "A4",
      margin: { top: "20mm", right: "20mm", bottom: "20mm", left: "20mm" },
    },
  );
  const path = await Deno.makeTempFile({ suffix: ".pdf" });
  try {
    await Deno.writeFile(path, bytes);
    const res = await new Deno.Command("pdftotext", {
      args: ["-bbox", path, "-"],
    }).output();
    const xml = new TextDecoder().decode(res.stdout);
    const re =
      /<word xMin="([\d.-]+)" yMin="([\d.-]+)" xMax="([\d.-]+)" yMax="[\d.-]+">([^<]*)<\/word>/g;
    return [...xml.matchAll(re)].map((m) => ({
      text: m[4],
      xMin: Number(m[1]),
      yMin: Number(m[2]),
      xMax: Number(m[3]),
    }));
  } finally {
    await Deno.remove(path).catch(() => {});
  }
}

/** Finds a word by its exact text. A word that ran into its neighbor is not found. */
function find(words: Word[], text: string): Word {
  const word = words.find((w) => w.text === text);
  assert(
    word,
    `Missing word "${text}" in: ${words.map((w) => w.text).join(" ")}`,
  );
  return word;
}

/** Asserts that a cell's words end before the text of the next column starts. */
function assertColumn(words: Word[], cell: string, nextStart: number) {
  for (const text of cell.split(" ")) {
    const word = find(words, text);
    assert(
      word.xMax <= nextStart + EPS,
      `"${text}" ends at ${word.xMax}, the next column starts at ${nextStart}`,
    );
  }
}

const PROSE = "The quick brown fox jumps over the lazy dog. ".repeat(12);

Deno.test("issue #19: nowrap cells get their full width and the other cells wrap", async () => {
  const cells = [
    "12/01/2026",
    "Legal services rendered in the month",
    "1001234-56.2026.8.26.0100",
    "Senior associate, R$ 516,65/h",
    "1:00",
    "R$ 12.516,65",
  ];
  const row = cells.map((c, i) =>
    `<td${i === 1 || i === 3 ? "" : ' class="nowrap"'}>${c}</td>`
  ).join("");
  const words = await renderWords(`<table><tr>${row}</tr></table>`);

  const starts = [
    "12/01/2026",
    "Legal",
    "1001234-56.2026.8.26.0100",
    "Senior",
    "1:00",
  ].map((text) => find(words, text).xMin);
  const amount = find(words, "12.516,65");
  // The last "R$" on the page is the amount's; the first one belongs to the hourly rate.
  const currency = words.filter((w) => w.text === "R$").at(-1);
  assert(currency, "Missing the currency of the amount");
  starts.push(currency.xMin);

  for (let i = 0; i < 5; i++) {
    // "R$" occurs in two cells, so it is checked with the amount below.
    const text = cells[i].replace("R$ ", "");
    assertColumn(words, text, starts[i + 1]);
  }
  assert(
    Math.abs(currency.yMin - amount.yMin) < EPS && currency.xMax < amount.xMin,
    "The amount wrapped",
  );
  assert(
    amount.xMax <= RIGHT + EPS,
    `The amount ends at ${amount.xMax}, past the right margin at ${RIGHT}`,
  );
  assert(
    find(words, "month").yMin > find(words, "Legal").yMin + 5,
    "The description should wrap to make room",
  );
});

Deno.test("issue #19: a long unbreakable word keeps its column as wide as itself", async () => {
  const word = "Pneumonoultramicroscopicsilicovolcanoconiosis";
  const words = await renderWords(
    `<table><tr><td>${word}</td><td>Start ${PROSE}${PROSE}</td></tr></table>`,
  );
  assertColumn(words, word, find(words, "Start").xMin);
  assert(words.every((w) => w.xMax <= RIGHT + EPS), "Text past the margin");
});

Deno.test("issue #19: a nowrap cell with colspan widens the columns it spans", async () => {
  const words = await renderWords(
    `<table>
      <tr><td colspan="2" class="nowrap">Reference 1001234-56.2026.8.26.0100</td><td>Start ${PROSE}</td></tr>
      <tr><td>One</td><td>Two</td><td>${PROSE}${PROSE}</td></tr>
    </table>`,
  );
  const start = find(words, "Start").xMin;
  assertColumn(words, "Reference 1001234-56.2026.8.26.0100", start);
  assertColumn(words, "One", find(words, "Two").xMin);
  assert(words.every((w) => w.xMax <= RIGHT + EPS), "Text past the margin");
});

Deno.test("issue #19: a table whose minimums do not fit overflows without overlapping cells", async () => {
  const filler = "that cannot wrap ".repeat(4);
  const words = await renderWords(
    `<table><tr>
      <td class="nowrap">First ${filler}end1</td>
      <td class="nowrap">Second ${filler}end2</td>
    </tr></table>`,
  );
  const second = find(words, "Second");
  assert(
    find(words, "end1").xMax <= second.xMin + EPS,
    "The first cell runs into the second",
  );
  assert(second.xMin > (LEFT + RIGHT) / 2, "The first column was squeezed");
});

Deno.test("issue #19: table-layout: fixed keeps its equal columns", async () => {
  const words = await renderWords(
    `<table style="table-layout: fixed"><tr>
      <td class="nowrap">A1</td><td>B1 ${PROSE}</td><td class="nowrap">C1</td>
    </tr><tr>
      <td class="nowrap">A2 text that is wider than a third of the table</td><td></td><td>C2</td>
    </tr></table>`,
  );
  const column = (RIGHT - LEFT) / 3;
  const first = find(words, "A1").xMin;
  for (const [text, i] of [["B1", 1], ["C1", 2], ["C2", 2]] as const) {
    const x = find(words, text).xMin;
    assert(
      Math.abs(x - first - i * column) < 1,
      `"${text}" starts at ${x}, expected ${first + i * column}`,
    );
  }
  assert(
    find(words, "table").xMax > find(words, "B1").xMin,
    "Fixed columns must not grow with their content",
  );
});
