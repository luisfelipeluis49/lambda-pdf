import { pdf, type PDFOptions } from "../mod.ts";

function assert(cond: unknown, msg?: string): asserts cond {
  if (!cond) throw new Error(msg ?? "Assertion failed");
}

function assertNear(
  actual: number,
  expected: number,
  tol: number,
  what: string,
) {
  assert(
    Math.abs(actual - expected) <= tol,
    `${what}: expected ${expected} +/- ${tol}, got ${actual}`,
  );
}

interface Word {
  text: string;
  xMin: number;
  yMin: number;
  xMax: number;
  yMax: number;
}

interface PageWords {
  width: number;
  height: number;
  words: Word[];
}

/** Words per page in PDF points, measured from the top-left corner of the page. */
async function readPages(
  bytes: Uint8Array,
  password?: string,
): Promise<PageWords[]> {
  const path = await Deno.makeTempFile({ suffix: ".pdf" });
  try {
    await Deno.writeFile(path, bytes);
    const auth = password === undefined ? [] : ["-upw", password];
    const out = await new Deno.Command("pdftotext", {
      args: [...auth, "-bbox", path, "-"],
    }).output();
    assert(out.success, new TextDecoder().decode(out.stderr));
    return new TextDecoder().decode(out.stdout).split("<page ").slice(1).map(
      (chunk) => {
        const size = chunk.match(/^width="([\d.]+)" height="([\d.]+)"/);
        assert(size, "missing page size in pdftotext -bbox output");
        const words = [...chunk.matchAll(
          /<word xMin="([-\d.]+)" yMin="([-\d.]+)" xMax="([-\d.]+)" yMax="([-\d.]+)">([^<]*)<\/word>/g,
        )].map((m) => ({
          text: m[5],
          xMin: Number(m[1]),
          yMin: Number(m[2]),
          xMax: Number(m[3]),
          yMax: Number(m[4]),
        }));
        return { width: Number(size[1]), height: Number(size[2]), words };
      },
    );
  } finally {
    await Deno.remove(path).catch(() => {});
  }
}

function word(page: PageWords, text: string): Word {
  const found = page.words.filter((w) => w.text === text);
  assert(found.length === 1, `expected "${text}" once, got ${found.length}`);
  return found[0];
}

function firstRow(page: PageWords): Word {
  const rows = page.words.filter((w) => /^Row\d+$/.test(w.text));
  assert(rows.length > 0, "no table rows on page");
  return rows.reduce((a, b) => (b.yMin < a.yMin ? b : a));
}

const height = (w: Word) => w.yMax - w.yMin;

const PX = 0.75;
const MARGIN_PX = 76;
const TABLE = `<table style="width:100%"><thead><tr><th>HeadName</th>` +
  `<th>HeadKind</th></tr></thead><tbody>${
    Array.from(
      { length: 120 },
      (_, i) => `<tr><td>Row${i + 1}</td><td>Text</td></tr>`,
    ).join("")
  }</tbody></table>`;
const FIXED =
  `<div style="position:fixed;top:0;left:0;font-size:16px">FixedTop</div>` +
  `<div style="position:fixed;bottom:0;right:0;font-size:16px">FixedBottom</div>`;
const HTML = `<body style="margin:0;font-size:16px">${FIXED}${TABLE}</body>`;
const OPTIONS: PDFOptions = {
  format: "A4",
  margin: {
    top: MARGIN_PX,
    right: MARGIN_PX,
    bottom: MARGIN_PX,
    left: MARGIN_PX,
  },
  displayHeaderFooter: true,
  headerTemplate: `<div style="font-size:16px">StaticHeader</div>`,
  footerTemplate: `<div style="font-size:16px">StaticFooter</div>`,
};

/** Checks the repeated blocks of `pages[1]` (drawn as shared forms). */
function checkPage2(pages: PageWords[], scale: number) {
  assert(pages.length >= 2, `expected several pages, got ${pages.length}`);
  const page = pages[1];
  const margin = MARGIN_PX * PX;
  const contentBottom = page.height - margin;
  const contentRight = page.width - margin;

  // Every block uses 16px text, so its height must match a normally painted row
  // (header and footer templates are not affected by `scale`).
  const row = firstRow(page);
  const rowH = height(row);
  for (const text of ["HeadName", "HeadKind", "FixedTop", "FixedBottom"]) {
    assertNear(height(word(page, text)), rowH, 0.1, `${text} height`);
  }
  for (const text of ["StaticHeader", "StaticFooter"]) {
    assertNear(height(word(page, text)), rowH / scale, 0.1, `${text} height`);
  }

  // Repeated <thead>: top of the content box, above the first row, with the same
  // columns and row distance as the original on page 1.
  const head = word(page, "HeadName");
  assert(
    head.yMin >= margin && head.yMin < margin + 5,
    `thead at top of content box, got y=${head.yMin}`,
  );
  assert(head.yMax <= row.yMin + 0.5, "thead must be above the first row");
  const head1 = word(pages[0], "HeadName");
  assertNear(head.xMin, head1.xMin, 0.1, "thead x");
  assertNear(
    row.yMin - head.yMin,
    firstRow(pages[0]).yMin - head1.yMin,
    2 * PX * scale + 0.1, // a page may break inside the 2px border-spacing
    "distance from thead to first row",
  );

  // position: fixed: corners of the content box.
  const top = word(page, "FixedTop");
  assertNear(top.xMin, margin, 0.5, "fixed top-left x");
  assertNear(top.yMin, margin, 0.5, "fixed top-left y");
  const bottom = word(page, "FixedBottom");
  assertNear(bottom.xMax, contentRight, 0.8, "fixed bottom-right x");
  assertNear(bottom.yMax, contentBottom, 0.8, "fixed bottom-right y");

  // Static templates: inside their margin bands.
  const header = word(page, "StaticHeader");
  assert(
    header.yMin >= 0 && header.yMax <= margin,
    `static header in top margin, got y=${header.yMin}..${header.yMax}`,
  );
  const footer = word(page, "StaticFooter");
  assert(
    footer.yMin >= contentBottom && footer.yMax <= page.height,
    `static footer in bottom margin, got y=${footer.yMin}..${footer.yMax}`,
  );
  assertNear(header.xMin, 0, 0.5, "static header x");
  assertNear(footer.xMin, 0, 0.5, "static footer x");
}

const VARIANTS: Array<[string, PDFOptions]> = [
  ["A4", {}],
  ["Letter", { format: "Letter" }],
  ["A4 landscape", { landscape: true }],
  ["scale 0.5", { scale: 0.5 }],
  ["scale 1.5", { scale: 1.5 }],
  ["untagged", { tagged: false }],
];

for (const [name, extra] of VARIANTS) {
  Deno.test(`#16: repeated blocks are upright, full size and in place on page 2 (${name})`, async () => {
    const options = { ...OPTIONS, ...extra };
    const pages = await readPages(await pdf(HTML, options));
    checkPage2(pages, options.scale ?? 1);

    // A single selected page is painted directly, without shared forms: every
    // word must land in the same place either way.
    const [direct] = await readPages(
      await pdf(HTML, { ...options, pageRanges: "2" }),
    );
    const key = (w: Word) => `${w.text}@${w.yMin.toFixed(0)}`;
    const sort = (p: PageWords) =>
      [...p.words].sort((a, b) =>
        a.text.localeCompare(b.text) || a.yMin - b.yMin || a.xMin - b.xMin
      );
    const shared = sort(pages[1]);
    const painted = sort(direct);
    assert(
      shared.length === painted.length,
      `word count: ${shared.length} vs ${painted.length}`,
    );
    shared.forEach((w, i) => {
      const d = painted[i];
      assert(w.text === d.text, `word order: ${key(w)} vs ${key(d)}`);
      for (const k of ["xMin", "yMin", "xMax", "yMax"] as const) {
        assertNear(w[k], d[k], 0.1, `${key(w)} ${k}`);
      }
    });
  });
}

Deno.test("#16: repeated blocks stay in place in encrypted and signed PDFs", async () => {
  const encrypted = await pdf(HTML, {
    ...OPTIONS,
    encryption: { userPassword: "secret" },
  });
  checkPage2(await readPages(encrypted, "secret"), 1);

  const signed = await pdf(HTML, {
    ...OPTIONS,
    sign: () => new Uint8Array(64),
  });
  checkPage2(await readPages(signed), 1);
});

Deno.test("#16: position:fixed without margins or templates lands at the page corners", async () => {
  const pages = await readPages(
    await pdf(
      `<body style="margin:0;font-size:16px">${FIXED}<div style="height:2200px">Body</div></body>`,
      { format: "A4" },
    ),
  );
  assert(pages.length >= 2, `expected several pages, got ${pages.length}`);
  for (const page of pages) {
    const top = word(page, "FixedTop");
    assertNear(top.xMin, 0, 0.5, "fixed top-left x");
    assertNear(top.yMin, 0, 0.5, "fixed top-left y");
    const bottom = word(page, "FixedBottom");
    assertNear(bottom.xMax, page.width, 0.8, "fixed bottom-right x");
    assertNear(bottom.yMax, page.height, 0.8, "fixed bottom-right y");
    assertNear(height(top), height(word(pages[0], "Body")), 0.1, "text height");
  }
});
