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

Deno.test("nesting up to the parser's depth limit does not overflow the Wasm stack", async () => {
  const probe = (await pdf("<p>probe</p>")).byteLength;
  const shapes: [string, string, string, number][] = [
    ["div", "<div>", "</div>", MAX_DOM_DEPTH],
    ["over the limit", "<div>", "</div>", MAX_DOM_DEPTH * 2],
    ["flex", "<div style='display:flex'>", "</div>", MAX_DOM_DEPTH],
    ["grid", "<div style='display:grid'>", "</div>", MAX_DOM_DEPTH],
    ["list", "<ul><li>", "</li></ul>", MAX_DOM_DEPTH / 2],
    ["table", "<table><tr><td>", "</td></tr></table>", MAX_DOM_DEPTH / 4],
  ];
  for (const [name, open, close, levels] of shapes) {
    const bytes = await pdf(nest(open, close, levels), { format: "A4" });
    assert(bytes.byteLength > 500, `${name}: ${bytes.byteLength} bytes`);
    await assertEngineIntact(probe, name);
  }
});

Deno.test("the engine recovers when the host call stack is exhausted", async () => {
  const probe = (await pdf("<p>probe</p>")).byteLength;
  const html = nest(
    "<div>a<span style='display:inline-block'>",
    "</span></div>",
    MAX_DOM_DEPTH / 2,
  );
  // Whether this shape fits depends on the host's stack size. Either way, the
  // next render must work.
  try {
    await pdf(html, { format: "A4" });
  } catch (err) {
    assert(err instanceof RangeError, `unexpected error: ${err}`);
  }
  await assertEngineIntact(probe, "stack exhaustion");
});
