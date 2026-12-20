import { brotliDecompressSync } from "node:zlib";
import puppeteer, { pdf } from "../mod.ts";
import { bytesToBase64 } from "../src/io.ts";

function assert(cond: unknown, msg?: string): asserts cond {
  if (!cond) throw new Error(msg ?? "Assertion failed");
}

async function inspectPdf(
  bytes: Uint8Array,
): Promise<
  { pages: number; fullText: string; bboxXml: string; fontsText: string }
> {
  const tmpPath = await Deno.makeTempFile({ suffix: ".pdf" });
  try {
    await Deno.writeFile(tmpPath, bytes);
    const infoRes = await new Deno.Command("pdfinfo", { args: [tmpPath] })
      .output();
    const info = new TextDecoder().decode(infoRes.stdout);
    const pagesMatch = info.match(/Pages:\s+(\d+)/);
    const pages = pagesMatch ? Number(pagesMatch[1]) : 0;

    const textRes = await new Deno.Command("pdftotext", {
      args: [tmpPath, "-"],
    }).output();
    const fullText = new TextDecoder().decode(textRes.stdout);

    const bboxRes = await new Deno.Command("pdftotext", {
      args: ["-bbox", tmpPath, "-"],
    }).output();
    const bboxXml = new TextDecoder().decode(bboxRes.stdout);

    const fontsRes = await new Deno.Command("pdffonts", {
      args: [tmpPath],
    }).output();
    const fontsText = new TextDecoder().decode(fontsRes.stdout);

    return { pages, fullText, bboxXml, fontsText };
  } finally {
    await Deno.remove(tmpPath).catch(() => {});
  }
}

function findWordXMin(bboxXml: string, word: string): number | null {
  const re = new RegExp(
    `<word xMin="([0-9.]+)"[^>]*>${
      word.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")
    }</word>`,
  );
  const m = bboxXml.match(re);
  return m ? Number(m[1]) : null;
}

function findWordBBoxes(
  bboxXml: string,
): Array<{ xMin: number; yMin: number; xMax: number; text: string }> {
  const out: Array<{ xMin: number; yMin: number; xMax: number; text: string }> =
    [];
  const re =
    /<word xMin="([0-9.]+)" yMin="([0-9.]+)" xMax="([0-9.]+)" yMax="[0-9.]+">([^<]*)<\/word>/g;
  let m: RegExpExecArray | null;
  while ((m = re.exec(bboxXml)) !== null) {
    out.push({
      xMin: Number(m[1]),
      yMin: Number(m[2]),
      xMax: Number(m[3]),
      text: m[4],
    });
  }
  return out;
}

const SERIF_TTF_BYTES = new Uint8Array(
  brotliDecompressSync(
    await Deno.readFile(
      new URL(
        "../assets/fonts/LiberationSerif-Regular.ttf.br",
        import.meta.url,
      ),
    ),
  ),
);

const MONO_TTF_BYTES = new Uint8Array(
  brotliDecompressSync(
    await Deno.readFile(
      new URL("../assets/fonts/LiberationMono-Regular.ttf.br", import.meta.url),
    ),
  ),
);

Deno.test("v0.8.4: Google Fonts unicode-range selects latin over earlier cyrillic-ext and skips unused remote subsets", async () => {
  const monoB64 = bytesToBase64(MONO_TTF_BYTES);
  const serifB64 = bytesToBase64(SERIF_TTF_BYTES);

  // 1. Inline @font-face with cyrillic-ext declared BEFORE latin (matching Google Fonts CSS2 order).
  const inlineHtml = `<!doctype html>
  <html>
    <head>
      <style>
        /* cyrillic-ext */
        @font-face {
          font-family: 'GoogleTest';
          font-style: normal;
          font-weight: 400;
          src: url("data:font/ttf;base64,${monoB64}") format("truetype");
          unicode-range: U+0460-052F, U+1C80-1C8A;
        }
        /* latin */
        @font-face {
          font-family: 'GoogleTest';
          font-style: normal;
          font-weight: 400;
          src: url("data:font/ttf;base64,${serifB64}") format("truetype");
          unicode-range: U+0000-00FF, U+0131;
        }
        body { font-family: 'GoogleTest', sans-serif; font-size: 16px; margin: 36px; }
      </style>
    </head>
    <body>
      <p>Hello Latin Subset 2026</p>
    </body>
  </html>`;

  const inlineBytes = await pdf(inlineHtml, { format: "A4" });
  const inlineInfo = await inspectPdf(inlineBytes);
  assert(inlineInfo.pages === 1, `Expected 1 page, got ${inlineInfo.pages}`);
  assert(
    inlineInfo.fullText.includes("Hello Latin Subset 2026"),
    `Expected ASCII text, got:\n${inlineInfo.fullText}`,
  );
  assert(
    inlineInfo.fontsText.includes("LiberationSerif"),
    `Expected latin subset font (LiberationSerif) to be embedded, got:\n${inlineInfo.fontsText}`,
  );
  assert(
    !inlineInfo.fontsText.includes("LiberationMono"),
    `Expected cyrillic-ext subset font (LiberationMono) NOT to be used for ASCII text, got:\n${inlineInfo.fontsText}`,
  );

  // 2. Remote stylesheet: verify unused cyrillic-ext font URL is NEVER fetched.
  const fetchedPaths: string[] = [];
  const server = Deno.serve({ hostname: "127.0.0.1", port: 0 }, (req) => {
    const pathname = new URL(req.url).pathname;
    fetchedPaths.push(pathname);
    if (pathname === "/fonts.css") {
      return new Response(
        `/* cyrillic-ext */
         @font-face {
           font-family: 'RemoteGoogle';
           font-weight: 100 900;
           src: url(/cyrillic-ext.ttf) format('truetype');
           unicode-range: U+0460-052F;
         }
         /* latin */
         @font-face {
           font-family: 'RemoteGoogle';
           font-weight: 100 900;
           src: url(/latin.ttf) format('truetype');
           unicode-range: U+0000-00FF;
         }`,
        { headers: { "content-type": "text/css" } },
      );
    }
    if (pathname === "/cyrillic-ext.ttf") {
      return new Response(MONO_TTF_BYTES, {
        headers: { "content-type": "font/ttf" },
      });
    }
    if (pathname === "/latin.ttf") {
      return new Response(SERIF_TTF_BYTES, {
        headers: { "content-type": "font/ttf" },
      });
    }
    return new Response("not found", { status: 404 });
  });

  try {
    const port = (server.addr as Deno.NetAddr).port;
    const browser = await puppeteer.launch({
      security: { allowedHosts: ["127.0.0.1"] },
    });
    try {
      const page = await browser.newPage();
      await page.setContent(`<!doctype html>
        <html>
          <head>
            <link rel="stylesheet" href="http://127.0.0.1:${port}/fonts.css">
            <style>body { font-family: 'RemoteGoogle', sans-serif; font-size: 16px; }</style>
          </head>
          <body><p>Only ASCII Latin Text Here</p></body>
        </html>`);
      const remoteBytes = await page.pdf({ format: "A4" });
      const remoteInfo = await inspectPdf(remoteBytes);
      assert(
        remoteInfo.fullText.includes("Only ASCII Latin Text Here"),
        `Expected remote text, got:\n${remoteInfo.fullText}`,
      );
      assert(
        remoteInfo.fontsText.includes("LiberationSerif"),
        `Expected latin font embedded, got:\n${remoteInfo.fontsText}`,
      );
      assert(
        fetchedPaths.includes("/latin.ttf"),
        `Expected /latin.ttf to be fetched, fetched: ${
          fetchedPaths.join(", ")
        }`,
      );
      assert(
        !fetchedPaths.includes("/cyrillic-ext.ttf"),
        `Expected unused /cyrillic-ext.ttf subset to be SKIPPED, fetched: ${
          fetchedPaths.join(", ")
        }`,
      );
    } finally {
      await browser.close();
    }
  } finally {
    await server.shutdown();
  }
});

Deno.test("v0.8.4: multi-font fallback itemization renders mixed Latin + Hebrew in sans-serif without tofu", async () => {
  const html = `<!doctype html>
  <html>
    <head>
      <style>
        body { font-family: sans-serif; font-size: 16px; margin: 36px; }
      </style>
    </head>
    <body>
      <p>Order #42 שלום world</p>
    </body>
  </html>`;

  const bytes = await pdf(html, { format: "A4" });
  const { pages, fullText, fontsText } = await inspectPdf(bytes);
  assert(pages === 1, `Expected 1 page, got ${pages}`);
  assert(
    fullText.includes("Order") && fullText.includes("#42") &&
      fullText.includes("שלום") && fullText.includes("world"),
    `Expected mixed Latin + Hebrew extracted cleanly, got:\n${fullText}`,
  );
  // OpenSans for Latin + LiberationSerif fallback for Hebrew.
  assert(
    fontsText.includes("OpenSans") && fontsText.includes("LiberationSerif"),
    `Expected both OpenSans (primary) and LiberationSerif (Hebrew fallback), got:\n${fontsText}`,
  );
});

Deno.test("v0.8.4: shaped and letter-spaced PDF text is searchable and accurately extracted by pdftotext", async () => {
  const html = `<!doctype html>
  <html>
    <head>
      <style>
        body { font-family: sans-serif; font-size: 15px; margin: 36px; }
        .spaced { letter-spacing: 0.8px; }
        .widespaced { letter-spacing: 2.5px; }
        .wordgap { word-spacing: 8px; }
        .ot { font-variant-numeric: tabular-nums; font-feature-settings: "liga" 1; }
      </style>
    </head>
    <body>
      <p class="spaced">SPACED-TITLE-2026</p>
      <p class="widespaced">TRACKED</p>
      <p class="wordgap">WIDE WORD SPACING</p>
      <p class="ot">Office efficiency cafe&#x0301; 1234567890</p>
    </body>
  </html>`;

  const bytes = await pdf(html, { format: "A4" });
  const { pages, fullText } = await inspectPdf(bytes);
  assert(pages === 1, `Expected 1 page, got ${pages}`);
  const nfc = fullText.normalize("NFC");
  assert(
    nfc.includes("SPACED-TITLE-2026"),
    `Expected letter-spaced text extracted cleanly, got:\n${nfc}`,
  );
  assert(
    nfc.replace(/\s+/g, "").includes("TRACKED"),
    `Expected wide-tracked text characters preserved, got:\n${nfc}`,
  );
  assert(
    nfc.includes("WIDE") && nfc.includes("WORD") && nfc.includes("SPACING"),
    `Expected word-spaced text extracted cleanly, got:\n${nfc}`,
  );
  assert(
    nfc.includes("Office") && nfc.includes("efficiency") &&
      nfc.includes("café") && nfc.includes("1234567890"),
    `Expected shaped OpenType/ligature/combining text extracted cleanly, got:\n${nfc}`,
  );
});

Deno.test("v0.8.4: CJK wrapping in 180px box, soft hyphen (&shy;), tabular-nums, and <bdi> BiDi isolation", async () => {
  const html = `<!doctype html>
  <html>
    <head>
      <style>
        body { font-family: sans-serif; font-size: 14px; margin: 36px; }
        .narrow { width: 180px; border: 1px solid #cbd5e1; padding: 6px; margin-bottom: 12px; }
        .wide { width: 420px; margin-bottom: 12px; }
        .nums { font-variant-numeric: tabular-nums; }
      </style>
    </head>
    <body>
      <div class="narrow">ONE_LINE_REF</div>
      <p>AFTER_REF_MARKER</p>
      <div class="narrow">日本語の「テスト」文章です。長いテキストも狭い箱の中で綺麗に折り返されます。さらに続けて複数行になることを確認します。</div>
      <p>AFTER_CJK_MARKER</p>
      <div class="narrow">super&shy;califragilistic&shy;expialidocious&shy;extraordinary</div>
      <div class="wide">super&shy;califragilistic</div>
      <p class="nums">Amount: 11111 vs 88888</p>
      <p>User <bdi>שלום</bdi>: 3 points</p>
      <ul dir="rtl" style="padding-right: 30px; padding-left: 0; width: 200px;">
        <li>RTL item</li>
      </ul>
    </body>
  </html>`;

  const bytes = await pdf(html, { format: "A4" });
  const { pages, fullText, bboxXml } = await inspectPdf(bytes);
  assert(pages === 1, `Expected 1 page, got ${pages}`);

  // Verify CJK block wrapped into multiple lines compared to the single-line reference box.
  const words = findWordBBoxes(bboxXml);
  const oneLineRef = words.find((w) => w.text.includes("ONE_LINE_REF"));
  const afterRef = words.find((w) => w.text.includes("AFTER_REF_MARKER"));
  const afterCjk = words.find((w) => w.text.includes("AFTER_CJK_MARKER"));
  assert(
    oneLineRef !== undefined && afterRef !== undefined &&
      afterCjk !== undefined,
    `Expected reference and CJK markers in bboxXml, got:\n${fullText}`,
  );
  const singleLineSpan = afterRef.yMin - oneLineRef.yMin;
  const cjkSpan = afterCjk.yMin - afterRef.yMin;
  assert(
    cjkSpan > singleLineSpan * 2.0,
    `Expected wrapped CJK block to span >2x single-line height (cjkSpan=${cjkSpan}, singleLineSpan=${singleLineSpan})`,
  );

  // Soft hyphen: invisible in wide box, visible `-` at each wrapped line end in narrow box
  // (inspect `-bbox` words because plain `pdftotext` de-hyphenates line-end hyphens).
  assert(
    words.some((w) => w.text === "supercalifragilistic"),
    `Expected unbroken soft-hyphen word without hyphen in wide box, got:\n${bboxXml}`,
  );
  const wrappedHyphenWord = words.find((w) =>
    w.text === "supercalifragilistic-" || w.text === "expialidocious-"
  );
  assert(
    wrappedHyphenWord !== undefined && wrappedHyphenWord.xMax < 200,
    `Expected narrow box wrapped soft-hyphen word with trailing '-' within 180px box, got:\n${bboxXml}`,
  );

  // Tabular nums & <bdi> BiDi isolation: `User` < `שלום` < `3` < `points`.
  assert(
    fullText.includes("11111") && fullText.includes("88888"),
    `Expected tabular-nums digits, got:\n${fullText}`,
  );
  const xUser = findWordXMin(bboxXml, "User");
  const shalomWord = words.find((w) =>
    w.text.includes("שלום") || w.text.includes("םולש")
  );
  const xThree = findWordXMin(bboxXml, "3");
  const xPoints = findWordXMin(bboxXml, "points");
  assert(
    xUser !== null && shalomWord !== undefined && xThree !== null &&
      xPoints !== null,
    `Expected <bdi> isolation words in bboxXml, got:\n${fullText}`,
  );
  assert(
    xUser < shalomWord.xMin && shalomWord.xMin < xThree && xThree < xPoints,
    `Expected <bdi> isolation order User(${xUser}) < שלום(${shalomWord.xMin}) < 3(${xThree}) < points(${xPoints})`,
  );
});
