import type { ComplexityFixture } from "../schema.ts";
import { TIER1_THERMAL_SHIPPING_LABEL } from "./tier1_thermal_shipping_label.ts";
import { TIER2_BUSINESS_INVOICE } from "./tier2_business_invoice.ts";
import { TIER3_MODERN_RESUME } from "./tier3_modern_resume.ts";
import { TIER4_FINANCIAL_LEDGER } from "./tier4_financial_ledger.ts";
import { TIER5_EXECUTIVE_REPORT } from "./tier5_executive_report.ts";
import {
  ADVERSARIAL_CASES,
  TIER6_STRESS_MEGADOC,
} from "./tier6_stress_adversarial.ts";

export {
  ADVERSARIAL_CASES,
  TIER1_THERMAL_SHIPPING_LABEL,
  TIER2_BUSINESS_INVOICE,
  TIER3_MODERN_RESUME,
  TIER4_FINANCIAL_LEDGER,
  TIER5_EXECUTIVE_REPORT,
  TIER6_STRESS_MEGADOC,
};

export const COMPLEXITY_FIXTURES: readonly ComplexityFixture[] = [
  TIER1_THERMAL_SHIPPING_LABEL,
  TIER2_BUSINESS_INVOICE,
  TIER3_MODERN_RESUME,
  TIER4_FINANCIAL_LEDGER,
  TIER5_EXECUTIVE_REPORT,
  TIER6_STRESS_MEGADOC,
];

export function getFixtureById(id: string): ComplexityFixture | undefined {
  return COMPLEXITY_FIXTURES.find((f) => f.id === id);
}
