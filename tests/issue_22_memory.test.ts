import assert from "node:assert/strict";
import { pdf, PDFMemoryLimitError } from "../mod.ts";
import { loadDefaultWasmModule } from "../src/wasm.ts";
import { registerWasmLoader } from "../src/wasm_bridge.ts";

const MIB = 1024 * 1024;
const WORDS =
  "The quick brown fox jumps over the lazy dog while seven wizards quietly brew potions near the river bank and count silver coins "
    .repeat(9);

function repeat(count: number, item: (i: number) => string): string {
  return Array.from({ length: count }, (_, i) => item(i)).join("");
}

function longParagraphs(count: number): string {
  return repeat(
    count,
    (i) => `<p>${i} ${WORDS.slice(i % 50, i % 50 + 1020)}</p>`,
  );
}

/** Starts over with a fresh engine and returns a function that reads its memory size. */
function freshEngine(): () => number {
  let size = () => 0;
  let first = true;
  registerWasmLoader(async (forceFresh) => {
    const mod = await loadDefaultWasmModule(forceFresh || first);
    first = false;
    size = () => mod.HEAPU8.byteLength;
    return mod;
  });
  return () => size();
}

// Memory never shrinks, so its size after a render is the peak of that render. The budgets are
// about 20% above what the documents take; 0.8.8 took two to five times as much.
const BUDGETS: [name: string, budgetMiB: number, html: string][] = [
  ["long paragraphs", 30, longParagraphs(1024)],
  [
    "justified paragraphs",
    32,
    `<style>p{text-align:justify}</style>${longParagraphs(1024)}`,
  ],
  [
    "one-line paragraphs",
    52,
    repeat(16_000, (i) => `<p>Line ${i} text</p>`),
  ],
  [
    "table rows",
    47,
    `<table>${
      repeat(
        5_000,
        (i) =>
          `<tr><td>Item ${i}</td><td>Some description</td><td>${
            i * 3
          }</td><td>${i}.50</td></tr>`,
      )
    }</table>`,
  ],
];

for (const [name, budgetMiB, html] of BUDGETS) {
  Deno.test(`issue #22: memory budget for ${name}`, async () => {
    const memory = freshEngine();
    await pdf(html);
    const usedMiB = memory() / MIB;
    assert.ok(
      usedMiB <= budgetMiB,
      `${usedMiB.toFixed(1)} MiB for ${
        (html.length / 1024).toFixed(0)
      } Ki characters, budget ${budgetMiB} MiB`,
    );
  });
}

Deno.test("issue #22: maxMemoryBytes rejects a document that is too large", async () => {
  const memory = freshEngine();
  const limit = 16 * MIB + 1000; // Not a whole number of 64 KiB pages.
  await assert.rejects(
    pdf(longParagraphs(2048), { maxMemoryBytes: limit }),
    (err: unknown) => {
      assert.ok(err instanceof PDFMemoryLimitError);
      assert.equal(err.name, "PDFMemoryLimitError");
      assert.equal(err.maxMemoryBytes, limit);
      assert.match(err.message, /too large/);
      return true;
    },
  );
  assert.ok(memory() <= limit);

  // The next render gets a fresh engine, and the limit applies to one render only.
  const small = await pdf("<p>small</p>", { maxMemoryBytes: limit });
  assert.equal(new TextDecoder().decode(small.slice(0, 5)), "%PDF-");
  await pdf(longParagraphs(1024));
  assert.ok(memory() > limit);
});

Deno.test("a refused allocation is not logged as a crash", async () => {
  freshEngine();
  const logged: unknown[][] = [];
  const original = { error: console.error, log: console.log };
  console.error = console.log = (...args: unknown[]) => void logged.push(args);
  try {
    await assert.rejects(
      pdf(longParagraphs(2048), { maxMemoryBytes: 16 * MIB }),
      PDFMemoryLimitError,
    );
  } finally {
    Object.assign(console, original);
  }
  assert.deepEqual(logged, []);
});

Deno.test("issue #22: a warm engine above the limit is replaced", async () => {
  const memory = freshEngine();
  await pdf(longParagraphs(1024));
  const limit = 16 * MIB;
  assert.ok(memory() > limit);

  // At the same time, so that only one of them may replace the engine.
  const both = await Promise.all([
    pdf("<p>one</p>", { maxMemoryBytes: limit }),
    pdf("<p>two</p>", { maxMemoryBytes: limit }),
  ]);
  assert.ok(both.every((bytes) => bytes.length > 500));
  assert.ok(memory() <= limit);
});

Deno.test("issue #22: a limit below the size of an idle engine rejects", async () => {
  freshEngine();
  await assert.rejects(
    pdf("<p>x</p>", { maxMemoryBytes: MIB }),
    PDFMemoryLimitError,
  );
  assert.ok((await pdf("<p>x</p>")).length > 500);
});

Deno.test("issue #22: maxMemoryBytes must be a positive integer", async () => {
  for (const maxMemoryBytes of [0, -1, 1.5, NaN, Infinity]) {
    await assert.rejects(pdf("<p>x</p>", { maxMemoryBytes }), RangeError);
  }
});
