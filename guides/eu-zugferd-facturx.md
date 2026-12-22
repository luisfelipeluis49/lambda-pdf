# Generate EU-Compliant ZUGFeRD / Factur-X PDF/A-3b E-Invoices on AWS Lambda & Cloudflare Workers for $0/mo

European B2B e-invoicing mandates are rapidly making hybrid **PDF/A-3b + EN 16931 XML** invoices (**ZUGFeRD 2.x** in Germany and **Factur-X 1.0** in France — both technically identical standards) a hard production requirement:

- **Germany (*Wachstumschancengesetz*):** Mandatory reception of EN 16931 e-invoices for all B2B companies since **January 1, 2025**; mandatory issuance from **January 1, 2027** (>€800k revenue) and **January 1, 2028** (all B2B).
- **France (*Réforme Facture Électronique*):** Mandatory reception for all VAT-registered businesses and issuance for large/mid-cap companies from **September 1, 2026**; SMEs and micro-enterprises from **September 1, 2027**.

Historically, producing a valid hybrid PDF/A-3b invoice in serverless Node.js/TypeScript required chaining **headless Chromium** (280 MB), **Ghostscript** (PDF/A-3b conversion), and a **Java/Python tool** (XML attachment + XMP patching) inside a bloated container.

With **`@pdfs/lambda-pdf` (`v0.8.7`)**, a single `pdf()` call renders your HTML/CSS invoice with Google Skia **and** runs a built-in pure-Rust PDF post-processor (`pdf_post.rs`) that emits:

1. **PDF/A-3b** XMP identification (`pdfaid:part = 3`, `pdfaid:conformance = B`) and embedded sRGB output intent.
2. **Factur-X 1.0 / ZUGFeRD 2.x XMP Extension Schema** (`urn:factur-x:pdfa:CrossIndustryDocument:invoice:1p0#` + `pdfaExtension:schemas` declaring `fx:DocumentType`, `fx:DocumentFileName`, `fx:Version`, `fx:ConformanceLevel`).
3. **Embedded XML attachment** in the PDF catalog `/Names /EmbeddedFiles` tree and `/AF` array with **`/AFRelationship /Alternative`** (via `relationship: "Alternative"`).
4. Optional **PDF/UA-1** accessibility tagging (`pdfua: true`).

All inside a **3.72 MB** ESM bundle (surviving **128 MB AWS Lambda** at `92.1 MB` peak PSS) or a **2.442 MiB** gzipped `wasm-lite` Cloudflare Worker with **zero Chromium** and **zero `nodejs_compat`**.

---

## Cost Reality Check: Running for $0/mo

| Platform | Free Allowance | `@pdfs/lambda-pdf` Cost Behavior |
|---|---|---|
| **AWS Lambda (`arm64`, 256 MB)** | **1,000,000 requests/mo + 400,000 GB-s/mo** (always-free tier) | At ~21.5 ms warm (`0.25 GB × 0.022 s = 0.0055 GB-s`), you can generate **1,000,000 invoices/month for $0.00** inside the Always Free Tier — and only **~$0.28 / 1M** beyond it! |
| **Cloudflare Workers** | **100,000 requests/day**, 3.000 MiB upload cap, **10 ms active CPU/request** on Free Plan | Both full (`2.788 MiB`) and `wasm-lite` (`2.442 MiB`) fit the **3 MiB Free upload cap**. Note: styled A4 invoices take **17–21.5 ms** CPU in `workerd`, which exceeds Free Plan's 10 ms CPU cap — so use **AWS Lambda Free Tier for $0/mo**, or **Workers Paid ($5/mo, up to 5 min CPU, ~$0.64/1M incremental)** for edge rendering. |

---

## Step 1: Install `@pdfs/lambda-pdf`

```sh
# Node.js 18+ / AWS Lambda / Cloudflare Workers / Bun
npm install @pdfs/lambda-pdf

# Or via JSR
npx jsr add @pdfs/lambda-pdf

# Deno
deno add jsr:@pdfs/lambda-pdf
```

---

## Step 2: Build the EN 16931 Factur-X / ZUGFeRD XML + Matching HTML

In a hybrid Factur-X / ZUGFeRD invoice, the **visual HTML** and the **embedded `factur-x.xml`** (UN/CEFACT Cross Industry Invoice `D16B`, EN 16931 profile) **must represent the exact same amounts, dates, VAT rates, and invoice number**. Generate both from one strongly typed `InvoiceData` object so they can never drift out of sync.

Create `invoice-builder.ts`:

```ts
export interface InvoiceLine {
  readonly id: string;
  readonly name: string;
  readonly quantity: number;
  readonly unitCode: "HUR" | "C62" | "DAY"; // UN/ECE Rec 20: HUR=hour, C62=unit, DAY=day
  readonly unitPriceNet: number;
  readonly vatRatePercent: number; // e.g., 19 (DE) or 20 (FR)
}

export interface EuInvoiceData {
  readonly invoiceNumber: string; // BT-1
  readonly issueDateYyyyMmDd: string; // BT-2 (YYYYMMDD for CII format 102)
  readonly dueDateYyyyMmDd: string; // BT-9
  readonly currency: "EUR"; // BT-5
  readonly buyerReference?: string; // BT-10 (required for German XRechnung / Leitweg-ID)
  readonly seller: {
    readonly name: string;
    readonly street: string;
    readonly postalCode: string;
    readonly city: string;
    readonly countryCode: "DE" | "FR" | string;
    readonly vatId: string; // BT-31, e.g. DE123456789
    readonly email: string;
    readonly iban: string; // BT-84
  };
  readonly buyer: {
    readonly name: string;
    readonly street: string;
    readonly postalCode: string;
    readonly city: string;
    readonly countryCode: "DE" | "FR" | string;
    readonly vatId?: string; // BT-48
  };
  readonly lines: readonly InvoiceLine[];
}

function escapeXml(value: string): string {
  return value
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;")
    .replaceAll("'", "&apos;");
}

function formatMoney(n: number): string {
  return n.toFixed(2);
}

function formatIsoDate(yyyymmdd: string): string {
  return `${yyyymmdd.slice(0, 4)}-${yyyymmdd.slice(4, 6)}-${yyyymmdd.slice(6, 8)}`;
}

/**
 * Generates an EN 16931 (COMFORT) Factur-X 1.0 / ZUGFeRD 2.x Cross Industry Invoice XML.
 */
export function buildFacturxXml(inv: EuInvoiceData): string {
  let lineTotalNet = 0;
  const taxBuckets = new Map<number, { basis: number; tax: number }>();

  const lineItemsXml = inv.lines
    .map((line) => {
      const net = Math.round(line.quantity * line.unitPriceNet * 100) / 100;
      lineTotalNet += net;

      const bucket = taxBuckets.get(line.vatRatePercent) ?? { basis: 0, tax: 0 };
      bucket.basis = Math.round((bucket.basis + net) * 100) / 100;
      taxBuckets.set(line.vatRatePercent, bucket);

      return `
    <ram:IncludedSupplyChainTradeLineItem>
      <ram:AssociatedDocumentLineDocument>
        <ram:LineID>${escapeXml(line.id)}</ram:LineID>
      </ram:AssociatedDocumentLineDocument>
      <ram:SpecifiedTradeProduct>
        <ram:Name>${escapeXml(line.name)}</ram:Name>
      </ram:SpecifiedTradeProduct>
      <ram:SpecifiedLineTradeAgreement>
        <ram:NetPriceProductTradePrice>
          <ram:ChargeAmount>${formatMoney(line.unitPriceNet)}</ram:ChargeAmount>
        </ram:NetPriceProductTradePrice>
      </ram:SpecifiedLineTradeAgreement>
      <ram:SpecifiedLineTradeDelivery>
        <ram:BilledQuantity unitCode="${line.unitCode}">${line.quantity}</ram:BilledQuantity>
      </ram:SpecifiedLineTradeDelivery>
      <ram:SpecifiedLineTradeSettlement>
        <ram:ApplicableTradeTax>
          <ram:TypeCode>VAT</ram:TypeCode>
          <ram:CategoryCode>${line.vatRatePercent > 0 ? "S" : "Z"}</ram:CategoryCode>
          <ram:RateApplicablePercent>${formatMoney(line.vatRatePercent)}</ram:RateApplicablePercent>
        </ram:ApplicableTradeTax>
        <ram:SpecifiedTradeSettlementLineMonetarySummation>
          <ram:LineTotalAmount>${formatMoney(net)}</ram:LineTotalAmount>
        </ram:SpecifiedTradeSettlementLineMonetarySummation>
      </ram:SpecifiedLineTradeSettlement>
    </ram:IncludedSupplyChainTradeLineItem>`;
    })
    .join("");

  let taxTotal = 0;
  const tradeTaxXml = [...taxBuckets.entries()]
    .map(([rate, bucket]) => {
      const tax = Math.round(bucket.basis * (rate / 100) * 100) / 100;
      bucket.tax = tax;
      taxTotal = Math.round((taxTotal + tax) * 100) / 100;
      return `
      <ram:ApplicableTradeTax>
        <ram:CalculatedAmount>${formatMoney(tax)}</ram:CalculatedAmount>
        <ram:TypeCode>VAT</ram:TypeCode>
        <ram:BasisAmount>${formatMoney(bucket.basis)}</ram:BasisAmount>
        <ram:CategoryCode>${rate > 0 ? "S" : "Z"}</ram:CategoryCode>
        <ram:RateApplicablePercent>${formatMoney(rate)}</ram:RateApplicablePercent>
      </ram:ApplicableTradeTax>`;
    })
    .join("");

  const grandTotal = Math.round((lineTotalNet + taxTotal) * 100) / 100;

  return `<?xml version="1.0" encoding="UTF-8"?>
<rsm:CrossIndustryInvoice
  xmlns:rsm="urn:un:unece:uncefact:data:standard:CrossIndustryInvoice:100"
  xmlns:ram="urn:un:unece:uncefact:data:standard:ReusableAggregateBusinessInformationEntity:100"
  xmlns:qdt="urn:un:unece:uncefact:data:standard:QualifiedDataType:100"
  xmlns:udt="urn:un:unece:uncefact:data:standard:UnqualifiedDataType:100">
  <rsm:ExchangedDocumentContext>
    <ram:GuidelineSpecifiedDocumentContextParameter>
      <ram:ID>urn:cen.eu:en16931:2017</ram:ID>
    </ram:GuidelineSpecifiedDocumentContextParameter>
  </rsm:ExchangedDocumentContext>
  <rsm:ExchangedDocument>
    <ram:ID>${escapeXml(inv.invoiceNumber)}</ram:ID>
    <ram:TypeCode>380</ram:TypeCode>
    <ram:IssueDateTime>
      <udt:DateTimeString format="102">${inv.issueDateYyyyMmDd}</udt:DateTimeString>
    </ram:IssueDateTime>
  </rsm:ExchangedDocument>
  <rsm:SupplyChainTradeTransaction>${lineItemsXml}
    <ram:ApplicableHeaderTradeAgreement>${
      inv.buyerReference
        ? `\n      <ram:BuyerReference>${escapeXml(inv.buyerReference)}</ram:BuyerReference>`
        : ""
    }
      <ram:SellerTradeParty>
        <ram:Name>${escapeXml(inv.seller.name)}</ram:Name>
        <ram:PostalTradeAddress>
          <ram:PostcodeCode>${escapeXml(inv.seller.postalCode)}</ram:PostcodeCode>
          <ram:LineOne>${escapeXml(inv.seller.street)}</ram:LineOne>
          <ram:CityName>${escapeXml(inv.seller.city)}</ram:CityName>
          <ram:CountryID>${escapeXml(inv.seller.countryCode)}</ram:CountryID>
        </ram:PostalTradeAddress>
        <ram:URIUniversalCommunication>
          <ram:URIID schemeID="EM">${escapeXml(inv.seller.email)}</ram:URIID>
        </ram:URIUniversalCommunication>
        <ram:SpecifiedTaxRegistration>
          <ram:ID schemeID="VA">${escapeXml(inv.seller.vatId)}</ram:ID>
        </ram:SpecifiedTaxRegistration>
      </ram:SellerTradeParty>
      <ram:BuyerTradeParty>
        <ram:Name>${escapeXml(inv.buyer.name)}</ram:Name>
        <ram:PostalTradeAddress>
          <ram:PostcodeCode>${escapeXml(inv.buyer.postalCode)}</ram:PostcodeCode>
          <ram:LineOne>${escapeXml(inv.buyer.street)}</ram:LineOne>
          <ram:CityName>${escapeXml(inv.buyer.city)}</ram:CityName>
          <ram:CountryID>${escapeXml(inv.buyer.countryCode)}</ram:CountryID>
        </ram:PostalTradeAddress>${
          inv.buyer.vatId
            ? `\n        <ram:SpecifiedTaxRegistration>\n          <ram:ID schemeID="VA">${escapeXml(inv.buyer.vatId)}</ram:ID>\n        </ram:SpecifiedTaxRegistration>`
            : ""
        }
      </ram:BuyerTradeParty>
    </ram:ApplicableHeaderTradeAgreement>
    <ram:ApplicableHeaderTradeDelivery />
    <ram:ApplicableHeaderTradeSettlement>
      <ram:InvoiceCurrencyCode>${inv.currency}</ram:InvoiceCurrencyCode>
      <ram:SpecifiedTradeSettlementPaymentMeans>
        <ram:TypeCode>58</ram:TypeCode>
        <ram:PayeePartyCreditorFinancialAccount>
          <ram:IBANID>${escapeXml(inv.seller.iban)}</ram:IBANID>
        </ram:PayeePartyCreditorFinancialAccount>
      </ram:SpecifiedTradeSettlementPaymentMeans>${tradeTaxXml}
      <ram:SpecifiedTradePaymentTerms>
        <ram:DueDateDateTime>
          <udt:DateTimeString format="102">${inv.dueDateYyyyMmDd}</udt:DateTimeString>
        </ram:DueDateDateTime>
      </ram:SpecifiedTradePaymentTerms>
      <ram:SpecifiedTradeSettlementHeaderMonetarySummation>
        <ram:LineTotalAmount>${formatMoney(lineTotalNet)}</ram:LineTotalAmount>
        <ram:TaxBasisTotalAmount>${formatMoney(lineTotalNet)}</ram:TaxBasisTotalAmount>
        <ram:TaxTotalAmount currencyID="${inv.currency}">${formatMoney(taxTotal)}</ram:TaxTotalAmount>
        <ram:GrandTotalAmount>${formatMoney(grandTotal)}</ram:GrandTotalAmount>
        <ram:DuePayableAmount>${formatMoney(grandTotal)}</ram:DuePayableAmount>
      </ram:SpecifiedTradeSettlementHeaderMonetarySummation>
    </ram:ApplicableHeaderTradeSettlement>
  </rsm:SupplyChainTradeTransaction>
</rsm:CrossIndustryInvoice>`;
}

/**
 * Generates matching A4 visual HTML for the exact same invoice data.
 */
export function buildInvoiceHtml(inv: EuInvoiceData): string {
  let subtotal = 0;
  let totalVat = 0;

  const rowsHtml = inv.lines
    .map((line) => {
      const net = Math.round(line.quantity * line.unitPriceNet * 100) / 100;
      const vat = Math.round(net * (line.vatRatePercent / 100) * 100) / 100;
      subtotal = Math.round((subtotal + net) * 100) / 100;
      totalVat = Math.round((totalVat + vat) * 100) / 100;
      return `<tr>
        <td>${escapeXml(line.id)}</td>
        <td>${escapeXml(line.name)}</td>
        <td class="num">${line.quantity}</td>
        <td class="num">€${formatMoney(line.unitPriceNet)}</td>
        <td class="num">${line.vatRatePercent}%</td>
        <td class="num">€${formatMoney(net)}</td>
      </tr>`;
    })
    .join("");

  const grandTotal = Math.round((subtotal + totalVat) * 100) / 100;

  return `<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <title>Invoice ${escapeXml(inv.invoiceNumber)}</title>
  <style>
    * { box-sizing: border-box; }
    body { font-family: sans-serif; color: #0f172a; font-size: 11px; line-height: 1.5; margin: 0; }
    .header { display: flex; justify-content: space-between; border-bottom: 2px solid #0f172a; padding-bottom: 14px; margin-bottom: 20px; }
    .header h1 { margin: 0; font-size: 20px; }
    .badge { display: inline-block; background: #e0f2fe; color: #0369a1; font-weight: 700; font-size: 9px; padding: 2px 8px; border-radius: 4px; margin-top: 4px; }
    .grid { display: grid; grid-template-columns: 1fr 1fr; gap: 16px; margin-bottom: 20px; }
    .box { background: #f8fafc; border: 1px solid #cbd5e1; border-radius: 6px; padding: 12px; }
    .box h2 { margin: 0 0 6px; font-size: 9px; text-transform: uppercase; letter-spacing: 0.06em; color: #64748b; }
    table { width: 100%; border-collapse: collapse; margin-bottom: 18px; }
    th { background: #0f172a; color: #ffffff; text-align: left; padding: 7px 8px; font-size: 10px; }
    td { padding: 7px 8px; border-bottom: 1px solid #e2e8f0; }
    .num { text-align: right; font-family: monospace; font-variant-numeric: tabular-nums; }
    .totals { width: 250px; margin-left: auto; background: #f8fafc; border: 1px solid #cbd5e1; border-radius: 6px; padding: 12px; }
    .totals .row { display: flex; justify-content: space-between; margin-bottom: 4px; }
    .totals .grand { border-top: 2px solid #0f172a; padding-top: 6px; margin-top: 6px; font-weight: 700; font-size: 13px; }
    .footer-note { margin-top: 24px; font-size: 9.5px; color: #475569; border-top: 1px solid #e2e8f0; padding-top: 10px; }
  </style>
</head>
<body>
  <div class="header">
    <div>
      <h1>${escapeXml(inv.seller.name)}</h1>
      <span class="badge">Factur-X / ZUGFeRD EN 16931 · PDF/A-3b</span>
    </div>
    <div style="text-align:right">
      <strong style="font-size:14px">Invoice ${escapeXml(inv.invoiceNumber)}</strong><br />
      Issue date: ${formatIsoDate(inv.issueDateYyyyMmDd)}<br />
      Due date: ${formatIsoDate(inv.dueDateYyyyMmDd)}
    </div>
  </div>

  <div class="grid">
    <div class="box">
      <h2>Seller</h2>
      <strong>${escapeXml(inv.seller.name)}</strong><br />
      ${escapeXml(inv.seller.street)}<br />
      ${escapeXml(inv.seller.postalCode)} ${escapeXml(inv.seller.city)} (${escapeXml(inv.seller.countryCode)})<br />
      VAT ID: ${escapeXml(inv.seller.vatId)}
    </div>
    <div class="box">
      <h2>Buyer</h2>
      <strong>${escapeXml(inv.buyer.name)}</strong><br />
      ${escapeXml(inv.buyer.street)}<br />
      ${escapeXml(inv.buyer.postalCode)} ${escapeXml(inv.buyer.city)} (${escapeXml(inv.buyer.countryCode)})${
        inv.buyer.vatId ? `<br />VAT ID: ${escapeXml(inv.buyer.vatId)}` : ""
      }
    </div>
  </div>

  <table>
    <thead>
      <tr>
        <th>Pos</th>
        <th>Description</th>
        <th class="num">Qty</th>
        <th class="num">Unit Net</th>
        <th class="num">VAT</th>
        <th class="num">Line Net</th>
      </tr>
    </thead>
    <tbody>${rowsHtml}</tbody>
  </table>

  <div class="totals">
    <div class="row"><span>Net Subtotal</span><span class="num">€${formatMoney(subtotal)}</span></div>
    <div class="row"><span>VAT Total</span><span class="num">€${formatMoney(totalVat)}</span></div>
    <div class="row grand"><span>Total Due (${inv.currency})</span><span class="num">€${formatMoney(grandTotal)}</span></div>
  </div>

  <div class="footer-note">
    SEPA Credit Transfer IBAN: <code>${escapeXml(inv.seller.iban)}</code> · Contact: ${escapeXml(inv.seller.email)}
  </div>
</body>
</html>`;
}
```

---

## Step 3A: Generate the PDF/A-3b E-Invoice on AWS Lambda ($0/mo Free Tier)

Note the exact `@pdfs/lambda-pdf` `PDFOptions` property names:
- **`metadata.pdfa: "3b"`** (lowercase `pdfa`)
- **`attachments[i].relationship: "Alternative"`** (emits `/AFRelationship /Alternative` in the PDF)

```ts
// lambda-handler.ts (Node.js 22 arm64, 256 MB RAM)
import { pdf, type PDFOptions } from "@pdfs/lambda-pdf";
import {
  buildFacturxXml,
  buildInvoiceHtml,
  type EuInvoiceData,
} from "./invoice-builder.ts";

export const handler = async (event: { body?: string }) => {
  const invoice: EuInvoiceData = JSON.parse(event.body ?? "{}");
  const html = buildInvoiceHtml(invoice);
  const facturxXml = buildFacturxXml(invoice);

  const options: PDFOptions = {
    format: "A4",
    printBackground: true,
    margin: { top: "18mm", right: "15mm", bottom: "18mm", left: "15mm" },
    displayHeaderFooter: true,
    footerTemplate:
      `<div style="font-size:8px;width:100%;text-align:center;color:#64748b;">` +
      `Page <span class="pageNumber"></span> of <span class="totalPages"></span>` +
      `</div>`,
    metadata: {
      title: `Invoice ${invoice.invoiceNumber}`,
      author: invoice.seller.name,
      subject: "EN 16931 Electronic Invoice (Factur-X / ZUGFeRD)",
      keywords: "invoice, factur-x, zugferd, en16931, pdfa-3b",
      creator: "Acme EU Billing Service",
      pdfa: "3b",
      pdfua: true,
    },
    attachments: [
      {
        name: "factur-x.xml",
        data: facturxXml,
        mimeType: "text/xml",
        relationship: "Alternative",
        description: "Factur-X / ZUGFeRD EN 16931 XML invoice data",
      },
    ],
    // Block outbound network fetches entirely when rendering self-contained invoices
    security: { allowNetwork: false, allowFileAccess: false },
    onWarning: (w) => console.warn(`[lambda-pdf:${w.code}] ${w.message}`),
  };

  const pdfBytes: Uint8Array = await pdf(html, options);

  return {
    statusCode: 200,
    headers: {
      "content-type": "application/pdf",
      "content-disposition": `attachment; filename="invoice-${invoice.invoiceNumber}.pdf"`,
    },
    isBase64Encoded: true,
    // CRITICAL: Always wrap Uint8Array in Buffer.from() — never call pdfBytes.toString("base64")!
    body: Buffer.from(pdfBytes).toString("base64"),
  };
};
```

---

## Step 3B: Generate the Same PDF/A-3b E-Invoice on Cloudflare Workers

Use `@pdfs/lambda-pdf/workers` + `@pdfs/lambda-pdf/wasm-lite` (**2.442 MiB** gzipped total upload, zero `nodejs_compat`):

```ts
// worker.ts
// npm package only. Installed from JSR, import "../node_modules/@pdfs/lambda-pdf/_wasm/lambda_pdf_wasm.wasm" instead.
import wasm from "@pdfs/lambda-pdf/wasm-lite.wasm";
import { init, pdf } from "@pdfs/lambda-pdf/workers";
import {
  buildFacturxXml,
  buildInvoiceHtml,
  type EuInvoiceData,
} from "./invoice-builder.ts";

// Top-level safe: lazy instantiation on first fetch (<1 ms startup).
init(wasm);

export default {
  async fetch(request: Request): Promise<Response> {
    if (request.method !== "POST") {
      return new Response("POST JSON EuInvoiceData to generate a PDF/A-3b invoice.", {
        status: 405,
      });
    }

    const invoice = (await request.json()) as EuInvoiceData;
    const html = buildInvoiceHtml(invoice);
    const facturxXml = buildFacturxXml(invoice);

    const bytes = await pdf(html, {
      format: "A4",
      printBackground: true,
      margin: { top: "18mm", right: "15mm", bottom: "18mm", left: "15mm" },
      metadata: {
        title: `Invoice ${invoice.invoiceNumber}`,
        author: invoice.seller.name,
        subject: "EN 16931 Electronic Invoice (Factur-X / ZUGFeRD)",
        pdfa: "3b",
        pdfua: true,
      },
      attachments: [
        {
          name: "factur-x.xml",
          data: facturxXml,
          mimeType: "text/xml",
          relationship: "Alternative",
          description: "Factur-X / ZUGFeRD EN 16931 XML invoice data",
        },
      ],
      security: { allowNetwork: false, allowFileAccess: false },
    });

    return new Response(new Uint8Array(bytes), {
      headers: {
        "content-type": "application/pdf",
        "content-disposition": `inline; filename="invoice-${invoice.invoiceNumber}.pdf"`,
      },
    });
  },
};
```

---

## Step 4: Validate Compliance (`veraPDF`, `pdfdetach`, & Mustangproject)

Never ship e-invoicing to production without automated validation in CI.

### 4.1 Verify Embedded XML Attachment (`poppler-utils`)

```sh
pdfdetach -list invoice-2026-1042.pdf
# Expected output:
# 1 embedded files
# 1: factur-x.xml

pdfdetach -save 1 -o extracted-factur-x.xml invoice-2026-1042.pdf
```

### 4.2 Validate PDF/A-3b Conformance with `veraPDF`

Using Docker (no local Java setup required):

```sh
docker run --rm -v "$PWD:/work" ghcr.io/verapdf/cli:latest \
  --flavour 3b /work/invoice-2026-1042.pdf
```

Or locally with the `verapdf` CLI:

```sh
verapdf --flavour 3b --format text invoice-2026-1042.pdf
# Expected: PASS /work/invoice-2026-1042.pdf
```

### 4.3 Validate EN 16931 Business Rules + Schematron with Mustangproject

`veraPDF` checks PDF/A-3b structure; **Mustangproject** validates both PDF/A-3b **and** the EN 16931 / ZUGFeRD / Factur-X XML Schematron rules (tax math, mandatory BT fields, XMP `fx:` metadata):

```sh
# Download latest Mustang-CLI jar from https://github.com/ZUGFeRD/mustangproject/releases
java -jar Mustang-CLI.jar \
  --action validate \
  --source invoice-2026-1042.pdf
```

---

## Production Checklist & Common Pitfalls

1. **Filename matters:** Use `"factur-x.xml"` (standard for both Factur-X 1.0 and ZUGFeRD 2.1+). Legacy ZUGFeRD 1.0 used `ZUGFeRD-invoice.xml`, which is rejected by modern EN 16931 validators.
2. **Never combine `metadata.pdfa` with `encryption`:** ISO 19005 (PDF/A) strictly forbids `/Encrypt`. `@pdfs/lambda-pdf` throws a `RangeError` if both are passed together.
3. **Avoid `opacity < 1` or transparent PNGs if strict PDF/A-3b checkers flag transparency groups:** Use opaque RGB colors and solid backgrounds (`printBackground: true`).
4. **Add PAdES digital signatures if required by your country/customer:** Pass `sign: async (digestSha256) => await kmsSignCms(digestSha256)` in `PDFOptions` to embed an ETSI CAdES detached signature without breaking `/ByteRange` offsets or PDF/A-3b conformance.
5. **Turn off outbound network fetches (`security: { allowNetwork: false }`):** For self-contained invoice HTML, disabling network I/O guarantees zero SSRF risk and predictable sub-25 ms render times.
