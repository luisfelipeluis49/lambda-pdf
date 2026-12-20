import { pdf } from "../mod.ts";

function assert(cond: unknown, msg?: string): asserts cond {
  if (!cond) throw new Error(msg ?? "Assertion failed");
}

async function extractPdfInfoAndText(
  bytes: Uint8Array,
): Promise<{ pages: number; text: string }> {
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
    const text = new TextDecoder().decode(textRes.stdout);
    return { pages, text };
  } finally {
    await Deno.remove(tmpPath).catch(() => {});
  }
}

Deno.test("v0.8.3: Tailwind v4 invoice/card with @layer, @property, oklch, color-mix, escaped selectors, nesting, Selectors L4, calc(%), and logical properties", async () => {
  const html = String.raw`<!doctype html>
<html lang="en" class="invoice-theme">
<head>
  <title>Tailwind v4 Invoice #TW-2026-083</title>
  <style>
    @layer theme, base, components, utilities;

    @property --tw-border-style {
      syntax: "*";
      inherits: false;
      initial-value: solid;
    }
    @property --tw-ring-inset {
      syntax: "*";
      inherits: false;
      initial-value: ;
    }
    @property --tw-shadow {
      syntax: "*";
      inherits: false;
      initial-value: 0 0 #0000;
    }

    @layer theme {
      html {
        font-size: 14px;
        --color-slate-900: oklch(20.8% 0.042 265.755);
        --color-slate-600: oklch(44.6% 0.043 257.281);
        --color-blue-600: oklch(54.6% 0.245 262.881);
        --color-emerald-600: oklch(59.6% 0.145 163.225);
        --spacing: 0.25rem;
      }
    }

    @layer base {
      *, ::after, ::before {
        box-sizing: border-box;
        border: 0 solid;
      }
      body {
        margin: 0;
        font-family: sans-serif;
        color: var(--color-slate-900);
        background-color: color(srgb 0.98 0.99 1);
      }
    }

    @layer components {
      .invoice-card {
        width: calc(100% - 24px);
        margin-inline: auto;
        margin-block: 1rem;
        padding-inline: 1.5rem;
        padding-block: 1.25rem;
        background: #ffffff;
        border-width: 1px;
        border-style: var(--tw-border-style);
        border-radius: 0.75rem;
        color: var(--color-slate-900);

        > .header-banner {
          background-image: linear-gradient(
            to right in oklab,
            var(--color-slate-900),
            var(--color-blue-600)
          );
          color: #ffffff;
          padding-inline: 1.25rem;
          padding-block: 1rem;
          border-radius: 0.5rem;
          display: flex;
          justify-content: space-between;
          align-items: center;
        }

        :where(& > .line-items > :not(:last-child)) {
          border-bottom-width: 1px;
          border-bottom-style: var(--tw-border-style);
          border-bottom-color: color-mix(in oklab, var(--color-slate-900) 15%, transparent);
        }

        @media (width >= 40rem) {
          padding-inline: 2rem;
        }
      }

      .status-pill:has(> .dot) {
        display: inline-flex;
        align-items: center;
        gap: 6px;
        padding-inline: 10px;
        padding-block: 4px;
        border-radius: calc(infinity * 1px);
        background-color: color-mix(in oklab, var(--color-emerald-600) 20%, transparent);
        color: var(--color-emerald-600);
        font-weight: bold;
        font-size: 0.85rem;
      }

      .dot {
        width: 8px;
        height: 8px;
        border-radius: 50%;
        background-color: var(--color-emerald-600);
      }

      .tag:not(.muted, .disabled) {
        font-weight: bold;
        color: var(--color-blue-600);
      }

      .centered-stamp {
        position: relative;
        left: 50%;
        transform: translate(-50%, 0%);
        text-align: center;
      }
    }

    @layer utilities {
      .flex { display: flex; }
      .justify-between { justify-content: space-between; }
      .w-1\/2 { width: 50%; }
      .p-1\.5 { padding: calc(var(--spacing) * 1.5); }
      .w-\[180px\] { width: 180px; }
      .bg-blue-600\/15 {
        background-color: color-mix(in oklab, var(--color-blue-600) 15%, transparent);
      }
      @media print {
        .print\:hidden { display: none; }
      }
    }
  </style>
</head>
<body>
  <div class="print:hidden">SCREEN-ONLY-TOOLBAR-MUST-NOT-APPEAR</div>

  <div class="invoice-card">
    <div class="header-banner">
      <div>
        <h1 style="margin: 0; font-size: clamp(18px, 2.5vw, 24px);">ACME Cloud Services</h1>
        <p style="margin: 4px 0 0 0;">Invoice #TW-2026-083</p>
      </div>
      <div class="status-pill"><span class="dot"></span>PAID</div>
    </div>

    <div class="flex justify-between" style="margin-block-start: 1rem;">
      <div class="w-1/2 p-1.5 bg-blue-600/15" style="border-radius: 6px;">
        <div class="tag">Bill To: Northwind Corp</div>
        <div class="tag muted">Account #NW-409</div>
      </div>
      <div class="w-[180px] p-1.5" style="text-align: right;">
        <div>Total Due</div>
        <div style="font-size: 1.5rem; font-weight: bold;">$1,450.00</div>
      </div>
    </div>

    <div class="line-items" style="margin-block-start: 1rem;">
      <div class="flex justify-between p-1.5">
        <span>Edge PDF Compute (Pro Plan)</span>
        <span>$1,200.00</span>
      </div>
      <div class="flex justify-between p-1.5">
        <span>Priority Support Add-on</span>
        <span>$250.00</span>
      </div>
    </div>

    <div class="centered-stamp" style="margin-block-start: 1rem; font-size: 0.85rem;">
      Thank you for your business
    </div>
  </div>
</body>
</html>`;

  const bytes = await pdf(html, { format: "A4", printBackground: true });
  assert(bytes.length > 2000, `Expected valid PDF, got ${bytes.length} bytes`);

  const { pages, text } = await extractPdfInfoAndText(bytes);
  assert(pages === 1, `Expected 1 page, got ${pages}`);
  assert(text.includes("ACME Cloud Services"), "Missing invoice heading");
  assert(text.includes("Invoice #TW-2026-083"), "Missing invoice number");
  assert(text.includes("PAID"), "Missing status pill text");
  assert(text.includes("Bill To: Northwind Corp"), "Missing bill-to text");
  assert(text.includes("$1,450.00"), "Missing total due");
  assert(text.includes("Edge PDF Compute"), "Missing line item 1");
  assert(text.includes("Priority Support Add-on"), "Missing line item 2");
  assert(
    text.includes("Thank you for your business"),
    "Missing centered stamp text",
  );
  assert(
    !text.includes("SCREEN-ONLY-TOOLBAR-MUST-NOT-APPEAR"),
    "Expected .print:hidden element to be omitted in print PDF",
  );
});
