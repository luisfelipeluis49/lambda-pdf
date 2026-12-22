import { pdf } from "../mod.ts";

function assert(cond: unknown, msg?: string): asserts cond {
  if (!cond) throw new Error(msg ?? "Assertion failed");
}

interface Word {
  page: number;
  xMin: number;
  xMax: number;
  yMin: number;
  text: string;
}

/** Words as `pdftotext -bbox` reports them, converted from PDF points to CSS px. */
async function pdfWords(html: string): Promise<Word[]> {
  const bytes = await pdf(
    `<!doctype html><html><head><style>
      body { margin: 0; font-family: serif; font-size: 16px; }
      p, div { margin: 0; width: 300px; }
    </style></head><body>${html}</body></html>`,
    { width: "600px", height: "400px" },
  );
  const path = await Deno.makeTempFile({ suffix: ".pdf" });
  try {
    await Deno.writeFile(path, bytes);
    const { stdout } = await new Deno.Command("pdftotext", {
      args: ["-bbox", path, "-"],
    }).output();
    const words: Word[] = [];
    let page = 0;
    const re =
      /<page |<word xMin="([-\d.]+)" yMin="([-\d.]+)" xMax="([-\d.]+)" yMax="[-\d.]+">([^<]*)</g;
    for (const m of new TextDecoder().decode(stdout).matchAll(re)) {
      if (m[1] === undefined) {
        page++;
      } else {
        const [xMin, yMin, xMax] = m.slice(1, 4).map((v) => Number(v) / 0.75);
        words.push({ page, xMin, xMax, yMin, text: m[4] });
      }
    }
    return words;
  } finally {
    await Deno.remove(path).catch(() => {});
  }
}

/** Left and right edges of every line, from top to bottom. */
async function lineEdges(
  html: string,
): Promise<{ page: number; y: number; left: number; right: number }[]> {
  const lines: { page: number; y: number; left: number; right: number }[] = [];
  for (const w of await pdfWords(html)) {
    const line = lines.find((l) =>
      l.page === w.page && Math.abs(l.y - w.yMin) < 4
    );
    if (line) {
      line.left = Math.min(line.left, w.xMin);
      line.right = Math.max(line.right, w.xMax);
    } else {
      lines.push({ page: w.page, y: w.yMin, left: w.xMin, right: w.xMax });
    }
  }
  return lines.sort((a, b) => a.page - b.page || a.y - b.y);
}

function assertNear(actual: number, expected: number, what: string) {
  assert(
    Math.abs(actual - expected) < 1,
    `${what}: expected ${expected}px, got ${actual.toFixed(2)}px`,
  );
}

const TEXT =
  "This paragraph should start sixty pixels to the right on its first line only.";

Deno.test("issue #17: text-indent moves only the first line (positive, negative, percentage, calc)", async () => {
  const cases: [string, number][] = [
    ["60px", 60],
    ["2em", 32],
    ["-40px", -40],
    ["10%", 30],
    ["calc(10% + 12px)", 42],
  ];
  for (const [value, px] of cases) {
    const lines = await lineEdges(
      `<p style="margin-left:50px;text-indent:${value}">${TEXT}</p>`,
    );
    assert(lines.length >= 2, `${value}: the paragraph must wrap`);
    assertNear(lines[0].left, 50 + px, `${value}, line 1`);
    assertNear(lines[1].left, 50, `${value}, line 2`);
    assert(lines[0].right <= 351, `${value}: line 1 must wrap inside the box`);
  }
});

Deno.test("issue #17: a percentage text-indent refers to the block's own content width", async () => {
  const lines = await lineEdges(
    `<p style="box-sizing:border-box;padding:0 50px;text-indent:10%">${TEXT}</p>`,
  );
  assertNear(lines[0].left, 70, "line 1");
  assertNear(lines[1].left, 50, "line 2");
});

Deno.test("issue #17: text-indent is on the right in RTL", async () => {
  const hebrew =
    "שלום עולם זהו טקסט ארוך מספיק כדי להישבר לשתי שורות לפחות בתוך";
  for (const px of [60, -40]) {
    const lines = await lineEdges(
      `<p dir="rtl" style="margin-left:50px;text-indent:${px}px">${hebrew}</p>`,
    );
    assert(lines.length >= 2, "the paragraph must wrap");
    assertNear(lines[0].right, 350 - px, `${px}px, line 1`);
    assertNear(lines[1].right, 350, `${px}px, line 2`);
  }
});

Deno.test("issue #17: text-indent with alignment, <br>, nested blocks and inline boxes", async () => {
  let lines = await lineEdges(
    `<p style="text-align:center;text-indent:60px">same<br>same</p>`,
  );
  assertNear(lines[0].left - lines[1].left, 30, "centered lines");

  lines = await lineEdges(
    `<p style="text-align:justify;text-indent:60px">${TEXT}</p>`,
  );
  assertNear(lines[0].left, 60, "justified line 1, left");
  assertNear(lines[0].right, 300, "justified line 1, right");
  assertNear(lines[1].left, 0, "justified line 2, left");

  lines = await lineEdges(
    `<div style="text-indent:60px">first<p>nested</p>after<br>break</div>`,
  );
  assertNear(lines[0].left, 60, "first line of the container");
  assertNear(lines[1].left, 60, "nested block inherits");
  assertNear(lines[2].left, 0, "text after a nested block");
  assertNear(lines[3].left, 0, "text after a forced break");

  lines = await lineEdges(
    `<div style="text-indent:60px"><span style="display:inline-block;width:30px;height:9px"></span>box</div>`,
  );
  assertNear(lines[0].left, 90, "text after a leading inline-block");
});

Deno.test("issue #17: text-indent widens auto table columns and flex items", async () => {
  for (
    const html of [
      `<table><tr><td style="text-indent:120px">one two</td><td>next</td></tr></table>`,
      `<div style="display:flex;gap:10px"><p style="width:auto;text-indent:120px">one two</p><span>next</span></div>`,
    ]
  ) {
    const words = await pdfWords(html);
    const [one, two, next] = ["one", "two", "next"].map((t) =>
      words.find((w) => w.text === t)
    );
    assert(one && two && next, `missing words in ${JSON.stringify(words)}`);
    assert(one.xMin >= 119, `indent missing: ${one.xMin}`);
    assertNear(two.yMin, one.yMin, "indented text stays on one line");
    assert(next.xMin >= two.xMax - 1, "indented text overlaps the next box");
  }
});

Deno.test("issue #17: a paragraph continuing on a new page is not indented again", async () => {
  const lines = await lineEdges(
    `<div style="height:300px"></div><p style="text-indent:60px">${
      Array(12).fill(TEXT).join(" ")
    }</p>`,
  );
  const second = lines.filter((l) => l.page === 2);
  assert(second.length > 0, "the paragraph must cross a page");
  assertNear(lines[0].left, 60, "first line of the paragraph");
  assertNear(lines[1].left, 0, "second line of the paragraph");
  for (const l of second) assertNear(l.left, 0, "line on page 2");
});
