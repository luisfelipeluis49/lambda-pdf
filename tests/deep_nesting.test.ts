import { pdf } from "../mod.ts";

function assert(cond: unknown, msg?: string): asserts cond {
  if (!cond) throw new Error(msg ?? "Assertion failed");
}

/** Levels kept by the HTML parser (`MAX_DOM_DEPTH` in `rs_lib/src/html.rs`). */
const MAX_DOM_DEPTH = 512;

const nest = (open: string, close: string, levels: number): string =>
  open.repeat(levels) + "DEEP" + close.repeat(levels);

/** Fails when an earlier render damaged the shared engine instance. */
async function assertEngineIntact(expected: number, after: string) {
  const { byteLength } = await pdf("<p>probe</p>");
  assert(
    byteLength === expected,
    `probe after ${after}: ${byteLength} bytes instead of ${expected}`,
  );
}

async function pdfText(bytes: Uint8Array): Promise<string> {
  const path = await Deno.makeTempFile({ suffix: ".pdf" });
  try {
    await Deno.writeFile(path, bytes);
    const out = await new Deno.Command("pdftotext", { args: [path, "-"] })
      .output();
    return new TextDecoder().decode(out.stdout);
  } finally {
    await Deno.remove(path);
  }
}

/**
 * Renders deep HTML. The host's own call stack may run out first, depending on
 * its size and on whether V8 has optimized the engine yet, and that is reported
 * as a RangeError. Overflowing the Wasm stack instead corrupts memory, which
 * shows up as missing text, another error, a hang, or a damaged next render.
 */
async function renderDeep(html: string): Promise<Uint8Array | null> {
  try {
    return await pdf(html, { format: "A4" });
  } catch (err) {
    assert(err instanceof RangeError, `unexpected error: ${err}`);
    return null;
  }
}

Deno.test("nesting up to the parser's depth limit does not corrupt the engine", async () => {
  const probe = (await pdf("<p>probe</p>")).byteLength;
  const shapes: [string, string, string, number][] = [
    ["div", "<div>", "</div>", 500],
    ["flex", "<div style='display:flex'>", "</div>", 500],
    ["grid", "<div style='display:grid'>", "</div>", 500],
    [
      "inline-block",
      "<div>a<span style='display:inline-block'>",
      "</span></div>",
      250,
    ],
  ];
  for (const [name, open, close, levels] of shapes) {
    // Just under the limit the text is kept, so painting recurses all the way too.
    const kept = await renderDeep(nest(open, close, levels));
    assert(
      kept === null || (await pdfText(kept)).includes("DEEP"),
      `${name}: text is missing`,
    );
    await assertEngineIntact(probe, name);
    // Past the limit the parser drops the text.
    await renderDeep(nest(open, close, MAX_DOM_DEPTH * 2));
    await assertEngineIntact(probe, `${name} past the limit`);
  }
});
