import type { ComplexityFixture } from "../schema.ts";
import { generateBarcodePng } from "./png_gen.ts";

const TRACKING_ID = "LP-9400-1118-9922-3847-10";
const BARCODE_URI = generateBarcodePng(TRACKING_ID, 280, 56);

const html = `<!doctype html>
<html lang="en">
  <head>
    <meta charset="utf-8" />
    <title>Shipping Label ${TRACKING_ID}</title>
    <style>
      * { box-sizing: border-box; }
      body {
        margin: 0;
        padding: 0;
        font-family: sans-serif;
        color: #0f172a;
        background: #ffffff;
        font-size: 11px;
        line-height: 1.3;
      }
      .label-frame {
        border: 2px solid #0f172a;
        border-radius: 6px;
        overflow: hidden;
      }
      .top-band {
        display: flex;
        justify-content: space-between;
        align-items: center;
        background: #0f172a;
        color: #ffffff;
        padding: 10px 12px;
      }
      .carrier-mark {
        font-size: 20px;
        font-weight: 700;
        letter-spacing: 1px;
      }
      .service-badge {
        background: #ffffff;
        color: #0f172a;
        font-weight: 700;
        font-size: 12px;
        padding: 4px 8px;
        border-radius: 4px;
        letter-spacing: 0.5px;
      }
      .routing-strip {
        display: flex;
        justify-content: space-between;
        align-items: center;
        padding: 8px 12px;
        border-bottom: 2px solid #0f172a;
        background: #f1f5f9;
      }
      .routing-zone {
        font-size: 14px;
        font-weight: 700;
      }
      .routing-meta {
        font-family: monospace;
        font-size: 10px;
        text-align: right;
      }
      .addresses {
        display: flex;
        flex-direction: column;
        border-bottom: 2px solid #0f172a;
      }
      .addr-box {
        padding: 10px 12px;
      }
      .addr-origin {
        border-bottom: 1px dashed #64748b;
        background: #ffffff;
      }
      .addr-dest {
        background: #f8fafc;
      }
      .addr-label {
        font-size: 9px;
        font-weight: 700;
        text-transform: uppercase;
        letter-spacing: 0.8px;
        color: #475569;
        margin-bottom: 3px;
      }
      .addr-name {
        font-size: 13px;
        font-weight: 700;
        margin-bottom: 2px;
      }
      .addr-dest .addr-name {
        font-size: 15px;
      }
      .parcel-specs {
        display: flex;
        justify-content: space-between;
        padding: 8px 12px;
        border-bottom: 2px solid #0f172a;
        font-size: 10px;
      }
      .spec-item {
        display: flex;
        flex-direction: column;
      }
      .spec-key {
        color: #64748b;
        font-size: 9px;
        text-transform: uppercase;
      }
      .spec-val {
        font-family: monospace;
        font-weight: 700;
        font-size: 11px;
      }
      .barcode-section {
        padding: 12px;
        display: flex;
        flex-direction: column;
        align-items: center;
        gap: 6px;
      }
      .barcode-img {
        display: block;
        width: 280px;
        height: 56px;
      }
      .tracking-code {
        font-family: monospace;
        font-size: 13px;
        font-weight: 700;
        letter-spacing: 1.2px;
      }
      .footer-note {
        border-top: 1px solid #cbd5e1;
        padding: 6px 12px;
        display: flex;
        justify-content: space-between;
        font-size: 9px;
        color: #475569;
      }
    </style>
  </head>
  <body>
    <div class="label-frame">
      <div class="top-band">
        <div class="carrier-mark">LAMBDA POST</div>
        <div class="service-badge">PRIORITY AIR</div>
      </div>

      <div class="routing-strip">
        <div class="routing-zone">ZONE 4B / EXPRESS</div>
        <div class="routing-meta">
          <div>HUB: US-EAST-01</div>
          <div>DATE: 2026-12-19</div>
        </div>
      </div>

      <div class="addresses">
        <div class="addr-box addr-origin">
          <div class="addr-label">From (Origin Fulfillment)</div>
          <div class="addr-name">Lambda Logistics Center #04</div>
          <div>800 Cloud Dispatch Way, Suite 200</div>
          <div>Ashburn, VA 20147 &bull; USA</div>
        </div>
        <div class="addr-box addr-dest">
          <div class="addr-label">Ship To (Recipient)</div>
          <div class="addr-name">Elena Rostova</div>
          <div>2140 Market Street, Apt 9B</div>
          <div>San Francisco, CA 94114 &bull; USA</div>
        </div>
      </div>

      <div class="parcel-specs">
        <div class="spec-item">
          <span class="spec-key">Weight</span>
          <span class="spec-val">2.40 KG</span>
        </div>
        <div class="spec-item">
          <span class="spec-key">Dimensions</span>
          <span class="spec-val">32x24x12 CM</span>
        </div>
        <div class="spec-item">
          <span class="spec-key">Order Ref</span>
          <span class="spec-val">ORD-88241</span>
        </div>
        <div class="spec-item">
          <span class="spec-key">Piece</span>
          <span class="spec-val">1 OF 1</span>
        </div>
      </div>

      <div class="barcode-section">
        <img class="barcode-img" src="${BARCODE_URI}" alt="Tracking Barcode" />
        <div class="tracking-code">${TRACKING_ID}</div>
      </div>

      <div class="footer-note">
        <span>NO SIGNATURE REQUIRED</span>
        <span>THERMAL 100x150MM</span>
      </div>
    </div>
  </body>
</html>`;

export const TIER1_THERMAL_SHIPPING_LABEL: ComplexityFixture = {
  id: "tier1-shipping-label",
  tier: 1,
  name: "Thermal Parcel Shipping Label",
  category: "Transactional / Logistics",
  description:
    "100mm x 150mm single-page thermal parcel shipping label with routing banner, origin/destination flex boxes, monospace tracking ID, and embedded procedural barcode PNG.",
  html,
  pdfOptions: {
    width: "100mm",
    height: "150mm",
    margin: { top: "4mm", right: "4mm", bottom: "4mm", left: "4mm" },
    printBackground: true,
    tagged: true,
  },
  expectedMinPages: 1,
  expectedMaxPages: 1,
};
