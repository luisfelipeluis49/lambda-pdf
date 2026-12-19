// @pdfs/lambda-pdf GitHub Pages client (zero dependencies, no build step).
// Hydrates every figure, chart, table and calculator from ./data/results.json.
// The HTML ships SSR fallback text with the same measured values, so the page
// reads correctly without JavaScript; this script replaces them with live data,
// formats money in the selected currency (USD / EUR / BRL) and draws the SVG charts.
//
// Kept as a classic-compatible script body (no import/export, no top-level
// await) so `node --check docs/app.js` parses it.

"use strict";

const CURRENCY_STORAGE_KEY = "lambda_pdf_currency";
const CURRENCY_CODES = ["USD", "EUR", "BRL"];
const DATA_URL = "./data/results.json";

const INSTALL_COMMANDS = {
  deno: "deno add jsr:@pdfs/lambda-pdf",
  node: "npx jsr add @pdfs/lambda-pdf",
  pnpm: "pnpm dlx jsr add @pdfs/lambda-pdf",
  bun: "bunx jsr add @pdfs/lambda-pdf",
};

// Chart colors (hex, because CSS variables are not valid in SVG presentation attributes).
const C = {
  lp: "#c2461f",
  lpRamp: ["#7f2d13", "#a63a17", "#c2461f", "#e3876a"],
  sl: "#64748b",
  slRamp: ["#273444", "#475569", "#64748b", "#94a3b8"],
  sl2: "#94a3b8",
  sl3: "#cbd5e1",
  sl4: "#e2e8f0",
  ink: "#141413",
  ink2: "#57534e",
  ink3: "#6f6a63",
  rule: "#e6e2d8",
  rule2: "#d6d1c4",
  card: "#ffffff",
  paper2: "#f4f1ea",
};

const state = {
  report: null,
  currency: "USD",
  rates: {},
  facts: {},
  charts: [],
  calcs: [],
  fxOverride: {},
};

/* ------------------------------------------------------------------------ */
/* Formatting                                                               */
/* ------------------------------------------------------------------------ */

function escHtml(value) {
  return String(value ?? "")
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;")
    .replaceAll("'", "&#39;");
}

/** Only http(s) or relative paths reach href/src. */
function safeUrl(raw) {
  const s = String(raw ?? "").trim();
  if (!s) return "#";
  if (s.startsWith("https://") || s.startsWith("http://")) return s;
  if (s.startsWith("./") || s.startsWith("/") || /^[a-zA-Z0-9._-]+(\/[a-zA-Z0-9._-]+)*$/.test(s)) return s;
  return "#";
}

function assetSrc(path) {
  const s = String(path ?? "").trim();
  if (!s) return "";
  if (s.startsWith("http://") || s.startsWith("https://") || s.startsWith("./") || s.startsWith("/")) return safeUrl(s);
  return safeUrl(`./${s}`);
}

function fmtNum(n, digits = 1) {
  if (!Number.isFinite(n)) return "—";
  return n.toLocaleString("en-US", { minimumFractionDigits: digits, maximumFractionDigits: digits });
}
function fmtInt(n) {
  if (!Number.isFinite(n)) return "—";
  return Math.round(n).toLocaleString("en-US");
}
function fmtMs(n) {
  if (!Number.isFinite(n)) return "—";
  return `${fmtNum(n, n < 10 ? 2 : n >= 1000 ? 0 : 1)} ms`;
}
function fmtMb(n) {
  if (!Number.isFinite(n)) return "—";
  return `${fmtNum(n, n >= 100 ? 0 : n >= 10 ? 1 : 2)} MB`;
}
/** Ratio as a multiplier: 2.7×, 24.9×, 67×, 75,758×. */
function fmtX(r) {
  if (!Number.isFinite(r)) return "—";
  if (r >= 1000) return `${fmtInt(r)}×`;
  if (r >= 50) return `${fmtNum(r, 0)}×`;
  return `${fmtNum(r, r < 1.1 ? 2 : 1)}×`;
}
/** Percent with enough precision to stay honest near 100%. */
function fmtPct(p) {
  if (!Number.isFinite(p)) return "—";
  const d = p >= 99.9 ? 3 : p >= 99 ? 2 : 1;
  return `${fmtNum(p, d)}%`;
}

function rateInfo(code) {
  return state.rates[code] || null;
}
function activeRate() {
  const info = rateInfo(state.currency);
  return info ? info.rateFromUsd : 1;
}
function activeCode() {
  return rateInfo(state.currency) ? state.currency : "USD";
}

/** Formats an amount already expressed in `code`. Adaptive precision keeps tiny per-PDF costs visible. */
function fmtCurrencyValue(v, code, opt = {}) {
  if (!Number.isFinite(v)) return "—";
  const info = rateInfo(code) || { locale: "en-US", symbol: "$" };
  const abs = Math.abs(v);
  const o = { style: "currency", currency: code };
  if (opt.axis) {
    o.notation = "compact";
    o.maximumSignificantDigits = 2;
  } else if (opt.compact && abs >= 10000) {
    o.notation = "compact";
    o.maximumFractionDigits = 1;
  } else if (abs >= 100) {
    o.minimumFractionDigits = 0;
    o.maximumFractionDigits = 0;
  } else if (abs >= 1 || abs === 0) {
    o.minimumFractionDigits = 2;
    o.maximumFractionDigits = 2;
  } else {
    o.minimumSignificantDigits = 2;
    o.maximumSignificantDigits = 2;
  }
  try {
    return new Intl.NumberFormat(info.locale, o).format(v);
  } catch {
    return `${info.symbol}${v.toFixed(2)}`;
  }
}

/** Formats a USD amount in the active currency (or an explicit rate, used by the calculator FX override). */
function fmtMoney(usd, opt = {}) {
  const code = activeCode();
  const rate = opt.rate ?? activeRate();
  return fmtCurrencyValue(usd * rate, code, opt);
}

/* ------------------------------------------------------------------------ */
/* AWS Lambda cost model — exact port of benchmarks/cost_model.ts           */
/* ------------------------------------------------------------------------ */

/**
 * Monthly AWS Lambda bill in USD for `volume` invocations.
 * INIT billed:   blended = (1 − r) × ceil(warm ms) + r × ceil(cold ms)   (computeLambdaCostWithInitUsdPer1M)
 * INIT unbilled: every invocation billed at ceil(warm ms)               (computeLambdaCostUsdPer1M)
 */
function lambdaCost(p, P) {
  const rate = p.arch === "arm64" ? P.awsArm64PerGbSecUsd : P.awsX86PerGbSecUsd;
  const r = Math.min(1, Math.max(0, p.coldRatio));
  const warmBilledMs = Math.ceil(Math.max(1, p.warmMs));
  const coldBilledMs = Math.ceil(Math.max(1, p.coldMs));
  const blendedSec = p.initBilling
    ? (1 - r) * (warmBilledMs / 1000) + r * (coldBilledMs / 1000)
    : warmBilledMs / 1000;
  const gbSeconds = (p.memMb / 1024) * blendedSec * p.volume;
  const computeUsd = gbSeconds * rate;
  const requestUsd = (p.volume / 1_000_000) * P.awsRequestsPer1MUsd;
  return {
    usd: computeUsd + requestUsd,
    rate,
    r,
    warmBilledMs,
    coldBilledMs,
    blendedSec,
    gbSeconds,
    computeUsd,
    requestUsd,
  };
}

function allWorkloads(report) {
  return [
    ...report.complexityWorkloads,
    ...report.migratedRepos.map((r) => ({ ...r.benchmark, repo: r })),
  ];
}

function findCompetitor(report, id) {
  return report.competitors.find((c) => c.id === id);
}

/** Builds every line of the TCO calculator for one scenario (monthly USD). */
function calcScenario(report, s) {
  const P = report.pricingAssumptions;
  const w = allWorkloads(report).find((x) => x.id === s.workloadId) || report.complexityWorkloads[0];
  const pptrWarm = report.warmSteadyState.find((x) => x.engine === "chromium");
  const pwWarm = report.warmSteadyState.find((x) => x.engine === "playwright");
  const pptrCold = report.coldStarts.find((x) => x.engine === "chromium");
  const pwCold = report.coldStarts.find((x) => x.engine === "playwright");
  // Playwright was measured on the canonical invoice; per-workload timings are
  // modeled by scaling Puppeteer's per-workload timings with the measured ratio.
  const pwWarmRatio = pwWarm && pptrWarm ? pwWarm.stats.p50Ms / pptrWarm.stats.p50Ms : 1;
  const pwColdRatio = pwCold && pptrCold ? pwCold.stats.p50Ms / pptrCold.stats.p50Ms : 1;
  const base = { volume: s.volume, coldRatio: s.coldRatio, initBilling: s.initBilling };

  const lines = [];
  const lp = lambdaCost({
    ...base,
    memMb: s.memMb,
    arch: s.arch,
    warmMs: w.lambdaPdf.warmP50Ms,
    coldMs: w.lambdaPdf.coldStartMs,
  }, P);
  lines.push({
    id: "lambda-pdf",
    kind: "lp",
    name: "@pdfs/lambda-pdf",
    sub: `${s.memMb} MB ${s.arch === "arm64" ? "arm64 Graviton" : "x86_64"}, measured`,
    usd: lp.usd,
    detail: { ...lp, memMb: s.memMb, arch: s.arch, warmMs: w.lambdaPdf.warmP50Ms, coldMs: w.lambdaPdf.coldStartMs },
  });

  const pp = lambdaCost({ ...base, memMb: 1769, arch: "x86_64", warmMs: w.chromium.warmP50Ms, coldMs: w.chromium.coldStartMs }, P);
  lines.push({
    id: "puppeteer",
    kind: "self",
    name: "Puppeteer (pptr.dev)",
    sub: "1769 MB x86_64 container image, measured",
    usd: pp.usd,
    detail: { ...pp, memMb: 1769, arch: "x86_64", warmMs: w.chromium.warmP50Ms, coldMs: w.chromium.coldStartMs },
  });

  const spColdMs = w.chromium.coldStartMs + P.sparticuzBrotliUnpackMs;
  const sp = lambdaCost({ ...base, memMb: 2048, arch: "x86_64", warmMs: w.chromium.warmP50Ms, coldMs: spColdMs }, P);
  lines.push({
    id: "puppeteer-sparticuz",
    kind: "self",
    name: "Puppeteer + @sparticuz/chromium",
    sub: `2048 MB x86_64 ZIP/layer, +${fmtInt(P.sparticuzBrotliUnpackMs)} ms /tmp unpack`,
    usd: sp.usd,
    detail: { ...sp, memMb: 2048, arch: "x86_64", warmMs: w.chromium.warmP50Ms, coldMs: spColdMs },
  });

  const pwWarmMs = w.chromium.warmP50Ms * pwWarmRatio;
  const pwColdMs = w.chromium.coldStartMs * pwColdRatio;
  const pw = lambdaCost({ ...base, memMb: 1769, arch: "x86_64", warmMs: pwWarmMs, coldMs: pwColdMs }, P);
  lines.push({
    id: "playwright",
    kind: "self",
    name: "Playwright (playwright.dev)",
    sub: `1769 MB x86_64, Puppeteer timings × ${fmtNum(pwWarmRatio, 3)} warm / × ${fmtNum(pwColdRatio, 3)} cold`,
    usd: pw.usd,
    detail: { ...pw, memMb: 1769, arch: "x86_64", warmMs: pwWarmMs, coldMs: pwColdMs },
  });

  for (const id of ["browserless", "pdfshift", "docraptor"]) {
    const c = findCompetitor(report, id);
    if (!c) continue;
    lines.push({
      id,
      kind: "saas",
      name: c.name,
      sub: `published price, ${fmtMoney(c.usdPer1MPdfs)} per 1M PDFs`,
      usd: (s.volume / 1_000_000) * c.usdPer1MPdfs,
      detail: null,
    });
  }
  return { workload: w, lines, pwWarmRatio, pwColdRatio };
}

/* ------------------------------------------------------------------------ */
/* Facts — every number quoted in prose is bound to a key here              */
/* ------------------------------------------------------------------------ */

function buildFacts(r) {
  const f = {};
  for (const c of r.competitors) {
    for (const k of ["deploymentSizeMb", "coldStartMs", "warmP50Ms", "warmP95Ms", "pdfsPerSec", "peakPssMb", "minLambdaMemoryMb", "usdPer1kPdfs", "usdPer1MPdfs"]) {
      f[`c.${c.id}.${k}`] = c[k];
    }
  }
  const lp = findCompetitor(r, "lambda-pdf");
  const pp = findCompetitor(r, "puppeteer");
  const sp = findCompetitor(r, "puppeteer-sparticuz");
  const pw = findCompetitor(r, "playwright");
  if (lp && pp) {
    f["ratio.warm"] = pp.warmP50Ms / lp.warmP50Ms;
    f["ratio.tput"] = lp.pdfsPerSec / pp.pdfsPerSec;
    f["ratio.size"] = pp.deploymentSizeMb / lp.deploymentSizeMb;
    f["ratio.cost"] = pp.usdPer1MPdfs / lp.usdPer1MPdfs;
    f["pct.cost"] = (1 - lp.usdPer1MPdfs / pp.usdPer1MPdfs) * 100;
    f["ratio.cold"] = pp.coldStartMs / lp.coldStartMs;
    f["ratio.pss"] = lp.peakPssMb / pp.peakPssMb;
  }
  if (lp && sp) {
    f["ratio.sizeSparticuz"] = sp.deploymentSizeMb / lp.deploymentSizeMb;
    f["ratio.coldSparticuz"] = sp.coldStartMs / lp.coldStartMs;
    f["pct.costSparticuz"] = (1 - lp.usdPer1MPdfs / sp.usdPer1MPdfs) * 100;
  }
  if (lp && pw) {
    f["ratio.warmPlaywright"] = pw.warmP50Ms / lp.warmP50Ms;
    f["pct.costPlaywright"] = (1 - lp.usdPer1MPdfs / pw.usdPer1MPdfs) * 100;
  }
  for (const [k, v] of Object.entries(r.packageSize)) f[`pkg.${k}`] = v;
  for (const [k, v] of Object.entries(r.pricingAssumptions)) f[`price.${k}`] = v;
  f["price.coldPct"] = r.pricingAssumptions.defaultColdStartRatio * 100;
  for (const c of r.coldStarts) {
    f[`cold.${c.engine}.p50`] = c.stats.p50Ms;
    f[`cold.${c.engine}.init`] = c.avgInitMs;
    f[`cold.${c.engine}.pss`] = c.peakPssMb;
  }
  for (const w of r.warmSteadyState) {
    f[`warm.${w.engine}.p50`] = w.stats.p50Ms;
    f[`warm.${w.engine}.p99`] = w.stats.p99Ms;
    f[`warm.${w.engine}.slope`] = w.rssSlopeKbPerIter;
    f[`warm.${w.engine}.pss`] = w.peakPssMb;
  }
  const all = allWorkloads(r);
  let maxWarm = null;
  let maxCold = null;
  for (const w of all) {
    const p = `w.${w.id}`;
    f[`${p}.lp.warm`] = w.lambdaPdf.warmP50Ms;
    f[`${p}.cr.warm`] = w.chromium.warmP50Ms;
    f[`${p}.lp.cold`] = w.lambdaPdf.coldStartMs;
    f[`${p}.cr.cold`] = w.chromium.coldStartMs;
    f[`${p}.speedupWarm`] = w.speedupWarm;
    f[`${p}.speedupCold`] = w.speedupCold;
    f[`${p}.crFasterWarm`] = w.lambdaPdf.warmP50Ms / w.chromium.warmP50Ms;
    f[`${p}.crFasterCold`] = w.lambdaPdf.coldStartMs / w.chromium.coldStartMs;
    f[`${p}.pages`] = w.lambdaPdf.pdf.pages;
    f[`${p}.ssim`] = w.comparison.visualSsim;
    f[`${p}.jaccard`] = w.comparison.textJaccard;
    f[`${p}.lp.pss`] = w.lambdaPdf.peakPssMb;
    f[`${p}.cr.pss`] = w.chromium.peakPssMb;
    f[`${p}.lp.kb`] = w.lambdaPdf.pdf.sizeKb;
    f[`${p}.cr.kb`] = w.chromium.pdf.sizeKb;
    if (!maxWarm || w.speedupWarm > maxWarm.speedupWarm) maxWarm = w;
    if (!maxCold || w.speedupCold > maxCold.speedupCold) maxCold = w;
  }
  if (maxWarm) f["max.speedupWarm"] = maxWarm.speedupWarm;
  if (maxCold) f["max.speedupCold"] = maxCold.speedupCold;
  f["count.workloads"] = all.length;
  f["count.tiers"] = r.complexityWorkloads.length;
  f["count.repos"] = r.migratedRepos.length;
  f["count.previews"] = all.length * 3;
  f["count.wins.warm"] = all.filter((w) => w.speedupWarm > 1).length;
  for (const c of r.costModel) {
    f[`cost.${c.workloadId}.lp`] = c.lambdaPdf256MbArmWithInitUsdPer1M;
    f[`cost.${c.workloadId}.pptr`] = c.puppeteer1769MbX86WithInitUsdPer1M;
    f[`cost.${c.workloadId}.sp`] = c.puppeteer2048MbSparticuzWithInitUsdPer1M;
    f[`cost.${c.workloadId}.savings`] = c.savingsPercentVs1769Mb;
  }
  const savings = r.costModel.map((c) => c.savingsPercentVs1769Mb);
  if (savings.length) {
    f["cost.minSavings"] = Math.min(...savings);
    f["cost.maxSavings"] = Math.max(...savings);
  }
  for (const [k, v] of Object.entries(r.environment)) f[`env.${k}`] = v;
  f["env.generatedAt"] = r.generatedAt;
  f["fx.asOf"] = r.currencyRates[0]?.asOf ?? "";
  for (const c of r.currencyRates) f[`fx.${c.code}`] = c.rateFromUsd;
  const t128 = r.lambdaTiers.find((t) => t.memoryMb === 128);
  if (t128) {
    f["tier128.lp.pss"] = t128.lambdaPdf.peakPssMb;
    f["tier128.cr.pss"] = t128.chromium.peakPssMb;
  }
  return f;
}

function fmtFact(value, fmt) {
  switch (fmt) {
    case "ms": return fmtMs(value);
    case "ms0": return `${fmtInt(value)} ms`;
    case "x": return fmtX(value);
    case "pct": return fmtPct(value);
    case "pct0": return `${fmtNum(value, 0)}%`;
    case "mb": return fmtMb(value);
    case "mb2": return `${fmtNum(value, 2)} MB`;
    case "num0": return fmtNum(value, 0);
    case "num1": return fmtNum(value, 1);
    case "num2": return fmtNum(value, 2);
    case "num3": return fmtNum(value, 3);
    case "int": return fmtInt(value);
    case "date": return String(value).slice(0, 10);
    case "money": return fmtMoney(value);
    default: return String(value);
  }
}

function applyBindings(root = document) {
  root.querySelectorAll("[data-bind]").forEach((el) => {
    const v = state.facts[el.dataset.bind];
    if (v === undefined || v === null || (typeof v === "number" && !Number.isFinite(v))) return;
    const fmt = el.dataset.fmt || "text";
    if (fmt === "money") {
      el.dataset.usd = String(v);
      return; // formatted by applyCurrency()
    }
    el.textContent = fmtFact(v, fmt);
  });
  root.querySelectorAll("[data-duo]").forEach((el) => {
    const [ka, kb] = el.dataset.duo.split(",");
    const a = state.facts[ka];
    const b = state.facts[kb];
    if (!Number.isFinite(a) || !Number.isFinite(b)) return;
    const max = Math.max(a, b);
    const bars = el.querySelectorAll(".duo-bar");
    if (bars[0]) bars[0].style.setProperty("--w", `${((a / max) * 100).toFixed(1)}%`);
    if (bars[1]) bars[1].style.setProperty("--w", `${((b / max) * 100).toFixed(1)}%`);
  });
}

/* ------------------------------------------------------------------------ */
/* Currency                                                                 */
/* ------------------------------------------------------------------------ */

function readStoredCurrency() {
  try {
    const v = localStorage.getItem(CURRENCY_STORAGE_KEY);
    return CURRENCY_CODES.includes(v) ? v : null;
  } catch {
    return null;
  }
}
function storeCurrency(code) {
  try {
    localStorage.setItem(CURRENCY_STORAGE_KEY, code);
  } catch {
    /* private mode / blocked storage: selection still applies for this visit */
  }
}

function syncCurrencyControls() {
  document.querySelectorAll("[data-currency-switch]").forEach((group) => {
    group.querySelectorAll("[data-currency]").forEach((btn) => {
      const on = btn.dataset.currency === state.currency;
      btn.setAttribute("aria-checked", on ? "true" : "false");
      btn.tabIndex = on ? 0 : -1;
    });
  });
}

function applyCurrency() {
  syncCurrencyControls();
  if (!state.report) return;
  document.querySelectorAll("[data-usd]").forEach((el) => {
    const usd = Number(el.dataset.usd);
    if (!Number.isFinite(usd)) return;
    el.textContent = fmtMoney(usd, { compact: el.dataset.compact === "1" });
  });
  const info = rateInfo(activeCode());
  document.querySelectorAll("[data-fx-note]").forEach((el) => {
    el.textContent = info && info.code !== "USD"
      ? `Converted at 1 USD = ${fmtNum(info.rateFromUsd, 2)} ${info.code} (reference rate as of ${info.asOf}).`
      : `Shown in US dollars. Switch currency in the top bar; EUR and BRL use reference rates as of ${state.facts["fx.asOf"] || "the benchmark date"}.`;
  });
  document.querySelectorAll("[data-currency-code]").forEach((el) => {
    el.textContent = activeCode();
  });
  state.charts.forEach(drawChart);
  state.calcs.forEach((fn) => fn());
}

function setCurrency(code, persist = true) {
  if (!CURRENCY_CODES.includes(code)) return;
  state.currency = code;
  if (persist) storeCurrency(code);
  applyCurrency();
}

function setupCurrencySwitch() {
  state.currency = readStoredCurrency() || "USD";
  document.querySelectorAll("[data-currency-switch]").forEach((group) => {
    const buttons = Array.from(group.querySelectorAll("[data-currency]"));
    buttons.forEach((btn, i) => {
      btn.addEventListener("click", () => setCurrency(btn.dataset.currency));
      btn.addEventListener("keydown", (e) => {
        let next = -1;
        if (e.key === "ArrowRight" || e.key === "ArrowDown") next = (i + 1) % buttons.length;
        if (e.key === "ArrowLeft" || e.key === "ArrowUp") next = (i - 1 + buttons.length) % buttons.length;
        if (e.key === "Home") next = 0;
        if (e.key === "End") next = buttons.length - 1;
        if (next >= 0) {
          e.preventDefault();
          setCurrency(buttons[next].dataset.currency);
          buttons[next].focus();
        }
      });
    });
  });
  syncCurrencyControls();
}

/* ------------------------------------------------------------------------ */
/* Chart primitives                                                         */
/* ------------------------------------------------------------------------ */

let chartSeq = 0;

function registerChart(el, render) {
  if (!el) return;
  const entry = { el, render, w: 0 };
  state.charts.push(entry);
  drawChart(entry);
  if (typeof ResizeObserver === "function") {
    let raf = 0;
    new ResizeObserver(() => {
      cancelAnimationFrame(raf);
      raf = requestAnimationFrame(() => {
        if (Math.round(el.clientWidth) !== entry.w) drawChart(entry);
      });
    }).observe(el);
  }
}

function drawChart(entry) {
  const w = Math.max(280, Math.round(entry.el.clientWidth || 640));
  entry.w = Math.round(entry.el.clientWidth || w);
  try {
    entry.el.innerHTML = entry.render(w);
  } catch (err) {
    console.error(err);
    entry.el.innerHTML = `<p class="chart-fallback">This chart couldn't be drawn (${escHtml(err.message)}). The table below has the same numbers.</p>`;
  }
}

function svgOpen(w, h, label) {
  return `<svg width="${w}" height="${h}" viewBox="0 0 ${w} ${h}" role="img" aria-label="${escHtml(label)}" xmlns="http://www.w3.org/2000/svg">`;
}

/** Bar with a 4px rounded data end and a square baseline. */
function barPath(x, y, w, h, r = 4) {
  if (w <= 0) return "";
  const rr = Math.min(r, w, h / 2);
  return `M${x},${y}h${w - rr}a${rr},${rr} 0 0 1 ${rr},${rr}v${h - 2 * rr}a${rr},${rr} 0 0 1 ${-rr},${rr}h${-(w - rr)}z`;
}

function tipAttr(text) {
  return `data-tip="${escHtml(text)}"`;
}

function niceMax(v) {
  if (!(v > 0)) return 1;
  const p = Math.pow(10, Math.floor(Math.log10(v)));
  for (const m of [1, 1.2, 1.5, 2, 2.5, 3, 4, 5, 6, 8, 10]) {
    if (m * p >= v) return m * p;
  }
  return 10 * p;
}
function linearTicks(max, count = 5) {
  const raw = max / count;
  const p = Math.pow(10, Math.floor(Math.log10(raw)));
  const step = [1, 2, 2.5, 5, 10].map((m) => m * p).find((s) => s >= raw) || p * 10;
  const out = [];
  for (let t = 0; t <= max + 1e-9; t += step) out.push(Math.round(t * 1e6) / 1e6);
  return out;
}

function truncate(s, n) {
  const str = String(s);
  return str.length > n ? `${str.slice(0, n - 1)}…` : str;
}

/**
 * Horizontal bar chart with direct end-of-bar value labels and an optional
 * right-hand annotation column (ratios). Rows: {label, sub, value, display,
 * color, annot, annotWin, tip}. Narrow widths stack the label above the bar.
 */
function hbarChart(o) {
  const width = o.width;
  const narrow = width < 600;
  const labelW = narrow ? 0 : (o.labelW || Math.min(250, Math.round(width * 0.3)));
  const annotW = o.annotW === undefined ? (narrow ? 64 : 104) : o.annotW;
  const valW = o.valW || (narrow ? 70 : 84);
  const hasRefs = o.refs && o.refs.length;
  const top = (hasRefs ? 30 : 8) + (o.annotHeader ? 6 : 0);
  const rowH = narrow ? 50 : (o.rows.some((r) => r.sub) ? 44 : 36);
  const barH = narrow ? 14 : 16;
  const x0 = narrow ? 0 : labelW + 12;
  const plotW = Math.max(60, width - x0 - annotW - valW);
  const plotH = o.rows.length * rowH;
  const axisY = top + plotH + 4;
  const h = axisY + 22;
  const [d0, d1] = o.domain;
  const sx = o.scale === "log"
    ? (v) => x0 + plotW * Math.max(0, (Math.log10(Math.max(v, d0)) - Math.log10(d0)) / (Math.log10(d1) - Math.log10(d0)))
    : (v) => x0 + plotW * Math.max(0, (v - d0) / (d1 - d0));
  const base = o.scale === "log" ? x0 : sx(0);

  let s = svgOpen(width, h, o.ariaLabel);
  // gridlines + ticks; thin labels so they never collide (long currency ticks on phones)
  const tickLabels = o.ticks.map((t) => o.tickFmt(t));
  const labelPx = Math.max(...tickLabels.map((l) => l.length)) * 6.4 + 10;
  const spacing = o.ticks.length > 1 ? Math.abs(sx(o.ticks[1]) - sx(o.ticks[0])) : plotW;
  const every = Math.max(1, Math.ceil(labelPx / Math.max(1, spacing)));
  o.ticks.forEach((t, i) => {
    const x = Math.round(sx(t)) + 0.5;
    s += `<line class="viz-grid" x1="${x}" x2="${x}" y1="${top - 4}" y2="${axisY}"/>`;
    if (i % every !== 0) return;
    const half = (tickLabels[i].length * 6.4) / 2;
    const anchor = x - half < 0 ? "start" : x + half > width ? "end" : "middle";
    s += `<text class="viz-tick" x="${anchor === "start" ? Math.max(0, x - 2) : x}" y="${axisY + 15}" text-anchor="${anchor}">${escHtml(tickLabels[i])}</text>`;
  });
  s += `<line class="viz-axis" x1="${base}" x2="${base}" y1="${top - 4}" y2="${axisY}"/>`;
  if (hasRefs) {
    for (const ref of o.refs) {
      const x = Math.round(sx(ref.value)) + 0.5;
      const anchor = x > x0 + plotW * 0.7 ? "end" : "start";
      const tx = anchor === "end" ? x - 4 : x + 4;
      s += `<line class="viz-ref" x1="${x}" x2="${x}" y1="${top - 22}" y2="${axisY}"/>`;
      s += `<text class="viz-ref-label" x="${tx}" y="${top - 12}" text-anchor="${anchor}">${escHtml(narrow ? ref.short || ref.label : ref.label)}</text>`;
    }
  }
  if (o.annotHeader && annotW) {
    s += `<text class="viz-sub" x="${width}" y="${top - 4}" text-anchor="end">${escHtml(narrow ? o.annotHeaderShort || o.annotHeader : o.annotHeader)}</text>`;
  }
  o.rows.forEach((row, i) => {
    const y = top + i * rowH;
    const barY = narrow ? y + 22 : y + (rowH - barH) / 2;
    const xEnd = Math.max(base + 2, sx(row.value));
    if (narrow) {
      s += `<text class="viz-label" x="0" y="${y + 14}"${row.bold ? ' font-weight="600"' : ""}>${escHtml(truncate(row.label, 44))}</text>`;
    } else {
      const ly = row.sub ? y + rowH / 2 - 3 : y + rowH / 2 + 4.5;
      s += `<text class="viz-label" x="${labelW}" y="${ly}" text-anchor="end"${row.bold ? ' font-weight="600"' : ""}>${escHtml(truncate(row.label, 36))}</text>`;
      if (row.sub) s += `<text class="viz-sub" x="${labelW}" y="${ly + 15}" text-anchor="end">${escHtml(truncate(row.sub, 40))}</text>`;
    }
    s += `<g ${tipAttr(row.tip || `${row.label}: ${row.display}`)}>`;
    s += `<rect x="${base}" y="${y + 2}" width="${Math.max(1, width - base - annotW)}" height="${rowH - 4}" fill="transparent"/>`;
    s += `<path d="${barPath(base, barY, xEnd - base, barH)}" fill="${row.color}"/>`;
    if (row.whisker) {
      const wx = sx(row.whisker);
      s += `<line x1="${xEnd}" x2="${wx}" y1="${barY + barH / 2}" y2="${barY + barH / 2}" stroke="${C.ink}" stroke-width="1"/>`;
      s += `<line x1="${wx}" x2="${wx}" y1="${barY + 3}" y2="${barY + barH - 3}" stroke="${C.ink}" stroke-width="1"/>`;
    }
    const vx = (row.whisker ? Math.max(xEnd, sx(row.whisker)) : xEnd) + 6;
    s += `<text class="viz-val" x="${vx}" y="${barY + barH / 2 + 4}">${escHtml(row.display)}</text>`;
    s += `</g>`;
    if (row.annot && annotW) {
      s += `<text class="viz-annot${row.annotWin ? " viz-annot-win" : ""}" x="${width}" y="${barY + barH / 2 + 4}" text-anchor="end">${escHtml(row.annot)}</text>`;
    }
  });
  return s + "</svg>";
}

/* ------------------------------------------------------------------------ */
/* Charts                                                                   */
/* ------------------------------------------------------------------------ */

function chartEconomics(report, width) {
  const rate = activeRate();
  const code = activeCode();
  const lp = findCompetitor(report, "lambda-pdf");
  const rows = [...report.competitors]
    .sort((a, b) => a.usdPer1MPdfs - b.usdPer1MPdfs)
    .map((c) => {
      const v = c.usdPer1MPdfs * rate;
      const isLp = c.id === "lambda-pdf";
      const ratio = c.usdPer1MPdfs / lp.usdPer1MPdfs;
      return {
        label: c.name,
        sub: c.category === "managed-saas" ? "published pricing" : c.category === "serverless-wasm" ? "256 MB arm64, measured" : c.id === "puppeteer-sparticuz" ? "2048 MB x86_64, measured + model" : "1769 MB x86_64, measured",
        value: v,
        display: fmtCurrencyValue(v, code),
        color: isLp ? C.lp : c.category === "managed-saas" ? C.sl2 : C.sl,
        annot: isLp ? "1×" : fmtX(ratio),
        annotWin: isLp,
        bold: isLp,
        tip: `${c.name}\n${fmtCurrencyValue(v, code)} per 1,000,000 PDFs\n${fmtMoney(c.usdPer1kPdfs)} per 1,000 PDFs\n${isLp ? "Baseline" : `${fmtX(ratio)} the cost of @pdfs/lambda-pdf`}\n${c.pricingNotes}`,
      };
    });
  const vals = rows.map((r) => r.value);
  const lo = Math.pow(10, Math.floor(Math.log10(Math.min(...vals))));
  const hi = Math.pow(10, Math.ceil(Math.log10(Math.max(...vals))));
  const ticks = [];
  for (let t = lo; t <= hi * 1.0001; t *= 10) ticks.push(t);
  return hbarChart({
    width,
    rows,
    scale: "log",
    domain: [lo, hi],
    ticks,
    tickFmt: (t) => fmtCurrencyValue(t, code, { axis: true }),
    annotHeader: "× lambda-pdf cost",
    annotHeaderShort: "× cost",
    ariaLabel: "Cost per one million PDFs for seven PDF rendering options, log scale",
  });
}

function chartPackage(report, width) {
  const p = report.packageSize;
  const rows = [
    { label: "@pdfs/lambda-pdf", sub: "single-file inline ESM", value: p.lambdaPdfInlineEsmMb, color: C.lp, bold: true },
    { label: "@sparticuz/chromium", sub: "brotli ZIP / Lambda layer", value: p.sparticuzZipReferenceMb, color: C.sl },
    { label: "Puppeteer / Playwright", sub: "Chromium binary directory", value: p.chromiumBinaryDirMb, color: C.sl },
    { label: "@sparticuz/chromium", sub: "unpacked into /tmp at INIT", value: p.sparticuzUnpackedReferenceMb, color: C.sl2 },
  ].map((r) => ({
    ...r,
    display: fmtMb(r.value),
    annot: r.color === C.lp ? "1×" : fmtX(r.value / p.lambdaPdfInlineEsmMb),
    annotWin: r.color === C.lp,
    tip: `${r.label} (${r.sub})\n${fmtNum(r.value, 2)} MB\n${r.color === C.lp ? "Baseline" : `${fmtX(r.value / p.lambdaPdfInlineEsmMb)} larger than @pdfs/lambda-pdf`}`,
  }));
  const max = niceMax(Math.max(p.awsLambdaUnzippedLimitMb, ...rows.map((r) => r.value)) * 1.02);
  return hbarChart({
    width,
    rows,
    scale: "linear",
    domain: [0, max],
    ticks: linearTicks(max, 6),
    tickFmt: (t) => `${fmtInt(t)} MB`,
    refs: [
      { value: p.awsLambdaZipLimitMb, label: `${fmtInt(p.awsLambdaZipLimitMb)} MB Lambda ZIP limit`, short: `${fmtInt(p.awsLambdaZipLimitMb)} MB ZIP` },
      { value: p.awsLambdaUnzippedLimitMb, label: `${fmtInt(p.awsLambdaUnzippedLimitMb)} MB unzipped limit`, short: `${fmtInt(p.awsLambdaUnzippedLimitMb)} MB unzipped` },
    ],
    annotHeader: "× lambda-pdf size",
    annotHeaderShort: "× size",
    ariaLabel: "Deployment size in megabytes compared with AWS Lambda package limits",
  });
}

const COLD_ORDER = ["lambda-pdf-deno", "chromium", "playwright", "lambda-pdf-node"];

function coldLabel(c) {
  if (c.competitorLabel) return c.competitorLabel;
  if (c.engine === "chromium") return "Puppeteer (pptr.dev)";
  if (c.engine === "playwright") return "Playwright (playwright.dev)";
  return c.engine === "lambda-pdf-node" ? "@pdfs/lambda-pdf (Node.js)" : "@pdfs/lambda-pdf (Deno)";
}

/** Splits a cold start into additive phases. Browser spawn is cumulative (import + launch). */
function coldPhases(c) {
  const isLp = c.engine.startsWith("lambda-pdf");
  const importMs = c.avgImportMs ?? 0;
  const launchMs = isLp ? 0 : Math.max(0, c.avgSpawnMs - importMs);
  const phases = [
    { key: "import", label: "Module import", ms: importMs },
    { key: "launch", label: "Browser launch", ms: launchMs },
    { key: "init", label: isLp ? "Wasm init" : "Page / context init", ms: c.avgInitMs },
    { key: "render", label: "First render", ms: c.avgFirstRenderMs },
  ];
  const sum = phases.reduce((a, p) => a + p.ms, 0);
  const other = c.stats.meanMs - sum;
  if (other > 1) phases.push({ key: "other", label: "Unattributed (process / IPC)", ms: other });
  return phases;
}

function coldRows(report) {
  const rows = COLD_ORDER.map((e) => report.coldStarts.find((c) => c.engine === e)).filter(Boolean).map((c) => ({
    label: coldLabel(c),
    isLp: c.engine.startsWith("lambda-pdf"),
    phases: coldPhases(c),
    p50: c.stats.p50Ms,
    p95: c.stats.p95Ms,
    src: c,
  }));
  const pp = rows.find((r) => r.src.engine === "chromium");
  if (pp) {
    const unpack = report.pricingAssumptions.sparticuzBrotliUnpackMs;
    rows.push({
      label: "Puppeteer + @sparticuz/chromium",
      isLp: false,
      modeled: true,
      phases: [{ key: "unpack", label: "Brotli unpack to /tmp (modeled)", ms: unpack }, ...pp.phases],
      p50: pp.p50 + unpack,
      p95: pp.p95 + unpack,
      src: null,
    });
  }
  return rows;
}

function chartColdStarts(report, width) {
  const rows = coldRows(report);
  const narrow = width < 600;
  const labelW = narrow ? 0 : Math.min(250, Math.round(width * 0.3));
  const x0 = narrow ? 0 : labelW + 12;
  const valW = narrow ? 86 : 100;
  const plotW = Math.max(80, width - x0 - valW);
  const rowH = narrow ? 52 : 40;
  const barH = narrow ? 16 : 20;
  const top = 8;
  const totals = rows.map((r) => Math.max(r.p50, r.phases.reduce((a, p) => a + p.ms, 0)));
  const max = niceMax(Math.max(...totals));
  const sx = (v) => x0 + (plotW * v) / max;
  const axisY = top + rows.length * rowH + 4;
  const h = axisY + 22;
  const id = `cs${++chartSeq}`;
  let s = svgOpen(width, h, "Cold-start phase decomposition: import, launch, init and first render");
  s += `<defs><pattern id="${id}-other" patternUnits="userSpaceOnUse" width="6" height="6" patternTransform="rotate(45)"><rect width="6" height="6" fill="${C.paper2}"/><line x1="0" y1="0" x2="0" y2="6" stroke="${C.ink3}" stroke-width="1.5"/></pattern>`;
  s += `<pattern id="${id}-unpack" patternUnits="userSpaceOnUse" width="7" height="7" patternTransform="rotate(135)"><rect width="7" height="7" fill="${C.sl4}"/><line x1="0" y1="0" x2="0" y2="7" stroke="${C.sl}" stroke-width="2"/></pattern></defs>`;
  for (const t of linearTicks(max, narrow ? 4 : 6)) {
    const x = Math.round(sx(t)) + 0.5;
    s += `<line class="viz-grid" x1="${x}" x2="${x}" y1="${top}" y2="${axisY}"/>`;
    s += `<text class="viz-tick" x="${x}" y="${axisY + 15}" text-anchor="middle">${fmtInt(t)} ms</text>`;
  }
  rows.forEach((r, i) => {
    const y = top + i * rowH;
    const barY = narrow ? y + 24 : y + (rowH - barH) / 2;
    if (narrow) s += `<text class="viz-label" x="0" y="${y + 15}"${r.isLp ? ' font-weight="600"' : ""}>${escHtml(r.label)}${r.modeled ? " (modeled)" : ""}</text>`;
    else {
      s += `<text class="viz-label" x="${labelW}" y="${y + rowH / 2 + (r.modeled ? -2 : 4.5)}" text-anchor="end"${r.isLp ? ' font-weight="600"' : ""}>${escHtml(truncate(r.label, 34))}</text>`;
      if (r.modeled) s += `<text class="viz-sub" x="${labelW}" y="${y + rowH / 2 + 12}" text-anchor="end">measured + 1,400 ms unpack model</text>`;
    }
    const ramp = r.isLp ? C.lpRamp : C.slRamp;
    let x = x0;
    const visible = r.phases.filter((p) => p.ms > 0.05);
    visible.forEach((p, j) => {
      const w = (plotW * p.ms) / max;
      const last = j === visible.length - 1;
      const gap = last ? 0 : 2;
      const fill = p.key === "other" ? `url(#${id}-other)` : p.key === "unpack" ? `url(#${id}-unpack)` : ramp[["import", "launch", "init", "render"].indexOf(p.key)];
      const tip = `${r.label}\n${p.label}: ${fmtMs(p.ms)}${p.key === "other" ? "\n(mean total minus the measured phases)" : ""}${p.key === "unpack" ? "\n@sparticuz/chromium decompresses Chromium into /tmp during INIT" : ""}`;
      const segW = Math.max(0.5, w - gap);
      s += `<g ${tipAttr(tip)}>`;
      s += last ? `<path d="${barPath(x, barY, segW, barH)}" fill="${fill}"/>` : `<rect x="${x}" y="${barY}" width="${segW}" height="${barH}" fill="${fill}"/>`;
      if (p.key === "unpack" && segW > 150) {
        s += `<text class="viz-val" x="${x + 8}" y="${barY + barH / 2 + 4}" fill="${C.ink}" stroke="${C.card}" stroke-width="4" stroke-linejoin="round" paint-order="stroke">+${fmtInt(p.ms)} ms /tmp unpack</text>`;
      }
      s += `</g>`;
      x += w;
    });
    const px = Math.round(sx(r.p50)) + 0.5;
    s += `<line x1="${px}" x2="${px}" y1="${barY - 4}" y2="${barY + barH + 4}" stroke="${C.ink}" stroke-width="1.5" ${tipAttr(`${r.label}\np50 ${fmtMs(r.p50)}, p95 ${fmtMs(r.p95)}`)}/>`;
    s += `<text class="viz-val" x="${Math.max(x, px) + 8}" y="${barY + barH / 2 + 4}">${fmtInt(r.p50)} ms</text>`;
  });
  return s + "</svg>";
}

function chartWarmLatency(report, width) {
  const lp = report.warmSteadyState.find((w) => w.engine === "lambda-pdf");
  const order = ["lambda-pdf", "chromium", "playwright"];
  const rows = order.map((e) => report.warmSteadyState.find((w) => w.engine === e)).filter(Boolean);
  const narrow = width < 600;
  const labelW = narrow ? 0 : Math.min(230, Math.round(width * 0.3));
  const x0 = narrow ? 0 : labelW + 12;
  const annotW = narrow ? 56 : 96;
  const valW = narrow ? 66 : 78;
  const plotW = Math.max(80, width - x0 - annotW - valW);
  const rowH = narrow ? 50 : 40;
  const top = 18;
  const max = niceMax(Math.max(...rows.map((r) => r.stats.maxMs)) * 1.05);
  const sx = (v) => x0 + (plotW * v) / max;
  const axisY = top + rows.length * rowH + 4;
  const h = axisY + 22;
  let s = svgOpen(width, h, "Warm steady-state latency distribution: min, p50, p95, p99 and max");
  for (const t of linearTicks(max, narrow ? 4 : 6)) {
    const x = Math.round(sx(t)) + 0.5;
    s += `<line class="viz-grid" x1="${x}" x2="${x}" y1="${top - 6}" y2="${axisY}"/>`;
    s += `<text class="viz-tick" x="${x}" y="${axisY + 15}" text-anchor="middle">${fmtInt(t)} ms</text>`;
  }
  s += `<text class="viz-sub" x="${width}" y="${top - 6}" text-anchor="end">${narrow ? "× λ p50" : "p50 × lambda-pdf"}</text>`;
  rows.forEach((r, i) => {
    const y = top + i * rowH;
    const cy = narrow ? y + 34 : y + rowH / 2;
    const isLp = r.engine === "lambda-pdf";
    const color = isLp ? C.lp : r.engine === "chromium" ? C.sl : C.sl2;
    const label = r.competitorLabel || (isLp ? "@pdfs/lambda-pdf" : r.engine);
    if (narrow) s += `<text class="viz-label" x="0" y="${y + 15}"${isLp ? ' font-weight="600"' : ""}>${escHtml(label)}</text>`;
    else s += `<text class="viz-label" x="${labelW}" y="${cy + 4.5}" text-anchor="end"${isLp ? ' font-weight="600"' : ""}>${escHtml(label)}</text>`;
    const st = r.stats;
    const tip = `${label} (${r.iterations} iterations)\nmin ${fmtMs(st.minMs)}\np50 ${fmtMs(st.p50Ms)}\np95 ${fmtMs(st.p95Ms)}\np99 ${fmtMs(st.p99Ms)}\nmax ${fmtMs(st.maxMs)}`;
    s += `<g ${tipAttr(tip)}>`;
    s += `<rect x="${x0}" y="${y + 2}" width="${plotW + valW}" height="${rowH - 4}" fill="transparent"/>`;
    s += `<line x1="${sx(st.minMs)}" x2="${sx(st.maxMs)}" y1="${cy}" y2="${cy}" stroke="${C.ink3}" stroke-width="1"/>`;
    s += `<rect x="${sx(st.p50Ms)}" y="${cy - 4}" width="${Math.max(2, sx(st.p95Ms) - sx(st.p50Ms))}" height="8" rx="2" fill="${color}" opacity="0.35"/>`;
    s += `<line x1="${sx(st.p99Ms)}" x2="${sx(st.p99Ms)}" y1="${cy - 7}" y2="${cy + 7}" stroke="${C.ink}" stroke-width="1.5"/>`;
    s += `<circle cx="${sx(st.p50Ms)}" cy="${cy}" r="6" fill="${color}" stroke="${C.card}" stroke-width="2"/>`;
    s += `<text class="viz-val" x="${sx(st.maxMs) + 8}" y="${cy + 4}">${fmtNum(st.p50Ms, 1)} ms</text>`;
    s += `</g>`;
    const ratio = st.p50Ms / lp.stats.p50Ms;
    s += `<text class="viz-annot${isLp ? " viz-annot-win" : ""}" x="${width}" y="${cy + 4}" text-anchor="end">${isLp ? "1×" : fmtX(ratio)}</text>`;
  });
  return s + "</svg>";
}

function renderSparks(report, width) {
  const rows = ["lambda-pdf", "chromium", "playwright"].map((e) => report.warmSteadyState.find((w) => w.engine === e)).filter(Boolean);
  const all = rows.flatMap((r) => r.memorySeriesMb.map((p) => p.rssMb));
  const lo = Math.floor(Math.min(...all) / 20) * 20;
  const hi = Math.ceil(Math.max(...all) / 20) * 20;
  const cols = width >= 760 ? 3 : 1;
  const cardW = Math.floor((width - (cols - 1) * 12) / cols) - 30;
  const sw = Math.max(160, cardW);
  const sh = 70;
  return `<div class="sparks">${rows.map((r) => {
    const isLp = r.engine === "lambda-pdf";
    const color = isLp ? C.lp : r.engine === "chromium" ? C.sl : C.sl2;
    const label = r.competitorLabel || "@pdfs/lambda-pdf";
    const pts = r.memorySeriesMb;
    const n = pts.length;
    const px = (i) => 4 + ((sw - 12) * i) / Math.max(1, n - 1);
    const py = (v) => 6 + (sh - 12) * (1 - (v - lo) / (hi - lo));
    const d = pts.map((p, i) => `${i ? "L" : "M"}${px(i).toFixed(1)},${py(p.rssMb).toFixed(1)}`).join("");
    const area = `${d}L${px(n - 1).toFixed(1)},${sh}L${px(0).toFixed(1)},${sh}Z`;
    const last = pts[n - 1];
    const first = pts[0];
    const peak = Math.max(...pts.map((p) => p.rssMb));
    const tip = `${label}\nRSS ${fmtNum(first.rssMb, 1)} MB → ${fmtNum(last.rssMb, 1)} MB over ${n} renders\npeak ${fmtNum(peak, 1)} MB\nOLS slope ${fmtNum(r.rssSlopeKbPerIter, 1)} KB/iter`;
    return `<div class="spark" ${tipAttr(tip)}>
      <div class="spark-head"><span>${escHtml(label)}</span><span class="mono">${r.rssSlopeKbPerIter > 0 ? "+" : ""}${fmtNum(r.rssSlopeKbPerIter, 0)} KB/render</span></div>
      <svg width="${sw}" height="${sh}" viewBox="0 0 ${sw} ${sh}" role="img" aria-label="${escHtml(`${label} RSS over ${n} renders, ${fmtNum(first.rssMb, 0)} to ${fmtNum(last.rssMb, 0)} MB`)}">
        <line class="viz-grid" x1="0" x2="${sw}" y1="${py(lo).toFixed(1)}" y2="${py(lo).toFixed(1)}"/>
        <line class="viz-grid" x1="0" x2="${sw}" y1="${py(hi).toFixed(1)}" y2="${py(hi).toFixed(1)}"/>
        <path d="${area}" fill="${color}" opacity="0.1"/>
        <path d="${d}" fill="none" stroke="${color}" stroke-width="2" stroke-linejoin="round" stroke-linecap="round"/>
        <circle cx="${px(n - 1)}" cy="${py(last.rssMb)}" r="4" fill="${color}" stroke="${C.card}" stroke-width="2"/>
      </svg>
      <div class="spark-foot"><span>${fmtNum(first.rssMb, 0)} → ${fmtNum(last.rssMb, 0)} MB</span><span>${n} renders</span></div>
    </div>`;
  }).join("")}</div>`;
}

/** Grouped horizontal bars: @pdfs/lambda-pdf vs Puppeteer per workload, warm p50 (with p95 whisker) or cold start. */
function chartWorkloads(list, metric, width) {
  const narrow = width < 600;
  const labelW = narrow ? 0 : Math.min(250, Math.round(width * 0.3));
  const x0 = narrow ? 0 : labelW + 12;
  const annotW = narrow ? 0 : 150;
  const valW = narrow ? 70 : 78;
  const plotW = Math.max(80, width - x0 - annotW - valW);
  const barH = 12;
  const groupH = narrow ? 82 : 50;
  const top = 18;
  const get = (side, w) => metric === "cold" ? w[side].coldStartMs : w[side].warmP50Ms;
  const getP95 = (side, w) => metric === "cold" ? null : w[side].warmP95Ms;
  const max = niceMax(Math.max(...list.flatMap((w) => [get("lambdaPdf", w), get("chromium", w), getP95("lambdaPdf", w) || 0, getP95("chromium", w) || 0])) * 1.02);
  const sx = (v) => x0 + (plotW * v) / max;
  const axisY = top + list.length * groupH + 2;
  const h = axisY + 22;
  let s = svgOpen(width, h, `${metric === "cold" ? "Cold start" : "Warm p50 latency"} per workload, @pdfs/lambda-pdf vs Puppeteer`);
  for (const t of linearTicks(max, narrow ? 4 : 6)) {
    const x = Math.round(sx(t)) + 0.5;
    s += `<line class="viz-grid" x1="${x}" x2="${x}" y1="${top - 6}" y2="${axisY}"/>`;
    s += `<text class="viz-tick" x="${x}" y="${axisY + 15}" text-anchor="middle">${fmtInt(t)} ms</text>`;
  }
  if (!narrow) s += `<text class="viz-sub" x="${width}" y="${top - 6}" text-anchor="end">result</text>`;
  list.forEach((w, i) => {
    const y = top + i * groupH;
    const lpV = get("lambdaPdf", w);
    const crV = get("chromium", w);
    const lpWins = lpV < crV;
    const ratio = lpWins ? crV / lpV : lpV / crV;
    const verdict = lpWins ? `${fmtX(ratio)} faster` : `Puppeteer ${fmtX(ratio)} faster`;
    const name = w.repo ? w.repo.repoName : `Tier ${w.tier}: ${w.name}`;
    const b1 = narrow ? y + 40 : y + (groupH - 2 * barH - 3) / 2;
    const b2 = b1 + barH + 3;
    if (narrow) {
      s += `<text class="viz-label" x="0" y="${y + 14}">${escHtml(truncate(name, 46))}</text>`;
      s += `<text class="viz-annot${lpWins ? " viz-annot-win" : ""}" x="0" y="${y + 28}">${escHtml(verdict)}</text>`;
    } else {
      s += `<text class="viz-label" x="${labelW}" y="${y + groupH / 2 - 2}" text-anchor="end">${escHtml(truncate(name, 36))}</text>`;
      s += `<text class="viz-sub" x="${labelW}" y="${y + groupH / 2 + 13}" text-anchor="end">${escHtml(truncate(`${w.lambdaPdf.pdf.pages} page${w.lambdaPdf.pdf.pages === 1 ? "" : "s"}, ${w.category}`, 42))}</text>`;
      s += `<text class="viz-annot${lpWins ? " viz-annot-win" : ""}" x="${width}" y="${y + groupH / 2 + 4}" text-anchor="end">${escHtml(verdict)}</text>`;
    }
    const pairs = [
      { side: "lambdaPdf", y: b1, color: C.lp, label: "@pdfs/lambda-pdf" },
      { side: "chromium", y: b2, color: C.sl, label: "Puppeteer (pptr.dev)" },
    ];
    for (const p of pairs) {
      const v = get(p.side, w);
      const p95 = getP95(p.side, w);
      const xEnd = sx(v);
      const tip = `${name}\n${p.label}\n${metric === "cold" ? "Cold start" : "Warm p50"} ${fmtMs(v)}${p95 ? `\nWarm p95 ${fmtMs(p95)}` : ""}\nPeak PSS ${fmtMb(w[p.side].peakPssMb)}, ${w[p.side].pdf.pages} page(s), ${fmtNum(w[p.side].pdf.sizeKb, 1)} KB`;
      s += `<g ${tipAttr(tip)}>`;
      s += `<rect x="${x0}" y="${p.y - 1}" width="${plotW + valW}" height="${barH + 2}" fill="transparent"/>`;
      s += `<path d="${barPath(x0, p.y, Math.max(2, xEnd - x0), barH)}" fill="${p.color}"/>`;
      let vx = xEnd;
      if (p95 && p95 > v) {
        const wx = sx(p95);
        s += `<line x1="${xEnd}" x2="${wx}" y1="${p.y + barH / 2}" y2="${p.y + barH / 2}" stroke="${C.ink}" stroke-width="1"/>`;
        s += `<line x1="${wx}" x2="${wx}" y1="${p.y + 2}" y2="${p.y + barH - 2}" stroke="${C.ink}" stroke-width="1"/>`;
        vx = wx;
      }
      s += `<text class="viz-val" x="${vx + 6}" y="${p.y + barH / 2 + 4}" font-size="11">${fmtNum(v, v >= 1000 ? 0 : 1)}</text>`;
      s += `</g>`;
    }
  });
  return s + "</svg>";
}

/* ------------------------------------------------------------------------ */
/* Tables & static renders                                                  */
/* ------------------------------------------------------------------------ */

function cellOrDash(v, fmt) {
  return v === null || v === undefined ? `<span class="cell-muted">—</span>` : fmt(v);
}

function renderCompetitorTable(report, el, variant) {
  if (!el) return;
  const lp = findCompetitor(report, "lambda-pdf");
  const money = (usd) => `<span data-usd="${usd}">${escHtml(fmtMoney(usd))}</span>`;
  const rows = report.competitors.map((c) => {
    const isLp = c.id === "lambda-pdf";
    const savePct = (1 - lp.usdPer1MPdfs / c.usdPer1MPdfs) * 100;
    const src = c.measurementSource === "measured" ? "measured" : c.measurementSource === "measured-plus-model" ? "measured + model" : "published price";
    const name = `<td class="cell-name"><a href="${escHtml(safeUrl(c.url))}" target="_blank" rel="noopener noreferrer">${escHtml(c.name)}</a><span class="cell-sub">${escHtml(c.engine)}</span></td>`;
    const savings = isLp ? `<td class="num cell-muted">baseline</td>` : `<td class="num cell-win">${fmtPct(savePct)}</td>`;
    const mult = isLp ? `<td class="num cell-muted">1×</td>` : `<td class="num">${fmtX(c.usdPer1MPdfs / lp.usdPer1MPdfs)}</td>`;
    if (variant === "economics") {
      return `<tr class="${isLp ? "row-lp" : ""}">${name}<td><span class="badge badge-src">${src}</span></td><td class="num">${money(c.usdPer1kPdfs)}</td><td class="num">${money(c.usdPer1MPdfs)}</td>${mult}${savings}</tr>`;
    }
    return `<tr class="${isLp ? "row-lp" : ""}">${name}
      <td class="num">${cellOrDash(c.deploymentSizeMb, fmtMb)}</td>
      <td class="num">${cellOrDash(c.coldStartMs, fmtMs)}</td>
      <td class="num">${cellOrDash(c.warmP50Ms, fmtMs)}</td>
      <td class="num">${cellOrDash(c.warmP95Ms, fmtMs)}</td>
      <td class="num">${cellOrDash(c.pdfsPerSec, (v) => fmtNum(v, 2))}</td>
      <td class="num">${cellOrDash(c.peakPssMb, fmtMb)}</td>
      <td class="num">${cellOrDash(c.minLambdaMemoryMb, (v) => `${fmtInt(v)} MB`)}</td>
      <td class="num">${money(c.usdPer1kPdfs)}</td>
      <td class="num">${money(c.usdPer1MPdfs)}</td>
      ${savings}
      <td><span class="badge badge-src">${src}</span></td></tr>`;
  });
  el.innerHTML = rows.join("");
}

function renderEnv(report) {
  const el = document.getElementById("env");
  if (!el) return;
  const e = report.environment;
  const items = [
    ["Generated", report.generatedAt.replace("T", " ").replace(/\.\d+Z$/, " UTC")],
    ["CPU", `${e.cpuModel} (${e.cpuCores} threads)`],
    ["OS / arch", `${e.os} ${e.arch}`],
    ["Deno", e.denoVersion],
    ["Node.js", e.nodeVersion],
    ["Puppeteer", `puppeteer-core@${e.puppeteerVersion}`],
    ["Playwright", `playwright-core@${e.playwrightVersion}`],
    ["Chromium", e.chromiumVersion],
    ["Memory accounting", e.resourceMode === "cgroup-v2" ? "cgroup v2" : "Linux PSS / VmHWM watchdog"],
    ["Package version", `@pdfs/lambda-pdf ${report.version}`],
  ];
  el.innerHTML = items.map(([k, v]) => `<div class="env-item"><div class="k">${escHtml(k)}</div><div class="v">${escHtml(v)}</div></div>`).join("");
}

function renderColdTable(report) {
  const el = document.getElementById("tbl-cold");
  if (!el) return;
  el.innerHTML = coldRows(report).map((r) => {
    const ph = Object.fromEntries(r.phases.map((p) => [p.key, p.ms]));
    const cls = r.isLp ? "row-lp" : "";
    return `<tr class="${cls}"><td class="cell-name">${escHtml(r.label)}${r.modeled ? '<span class="cell-sub">measured Puppeteer + modeled unpack</span>' : ""}</td>
      <td class="num">${r.src ? r.src.stats.samples : "—"}</td>
      <td class="num">${ph.unpack ? fmtNum(ph.unpack, 0) : "—"}</td>
      <td class="num">${fmtNum(ph.import ?? 0, 1)}</td>
      <td class="num">${ph.launch ? fmtNum(ph.launch, 1) : "—"}</td>
      <td class="num">${fmtNum(ph.init ?? 0, 1)}</td>
      <td class="num">${fmtNum(ph.render ?? 0, 1)}</td>
      <td class="num">${ph.other ? fmtNum(ph.other, 1) : "—"}</td>
      <td class="num"><strong>${fmtNum(r.p50, 1)}</strong></td>
      <td class="num">${fmtNum(r.p95, 1)}</td>
      <td class="num">${r.src ? fmtNum(r.src.peakPssMb, 1) : "—"}</td></tr>`;
  }).join("");
}

function renderWarmTable(report) {
  const el = document.getElementById("tbl-warm");
  if (!el) return;
  el.innerHTML = ["lambda-pdf", "chromium", "playwright"].map((e) => report.warmSteadyState.find((w) => w.engine === e)).filter(Boolean).map((w) => {
    const isLp = w.engine === "lambda-pdf";
    return `<tr class="${isLp ? "row-lp" : ""}"><td class="cell-name">${escHtml(w.competitorLabel || "@pdfs/lambda-pdf")}</td>
      <td class="num">${w.iterations}</td>
      <td class="num">${fmtNum(w.stats.p50Ms, 2)}</td>
      <td class="num">${fmtNum(w.stats.p95Ms, 2)}</td>
      <td class="num">${fmtNum(w.stats.p99Ms, 2)}</td>
      <td class="num">${fmtNum(w.stats.stddevMs, 2)}</td>
      <td class="num">${fmtNum(w.pdfsPerSec, 2)}</td>
      <td class="num">${fmtNum(w.peakPssMb, 1)}</td>
      <td class="num">${fmtNum(w.rssSlopeKbPerIter, 1)}</td></tr>`;
  }).join("");
}

function renderTierMatrix(report) {
  const el = document.getElementById("tier-matrix");
  if (!el) return;
  const cell = (side, mem, isLp) => {
    const pct = (side.peakPssMb / mem) * 100;
    const over = !side.survived;
    return `<div class="tier-cell" ${tipAttr(`${isLp ? "@pdfs/lambda-pdf" : "Puppeteer + Chromium"} at ${mem} MB\n${side.survived ? "Survived" : side.failureReason || "OOM"}\nPeak PSS ${fmtNum(side.peakPssMb, 1)} MB (${fmtNum(pct, 0)}% of limit)\nTotal ${fmtMs(side.totalMs)}`)}>
      <div class="tier-cell-top">${side.survived ? '<span class="badge badge-pass">✓ Pass</span>' : '<span class="badge badge-fail">✕ OOM</span>'}<span>${fmtMs(side.totalMs)}</span></div>
      <div class="meter ${isLp ? "lp" : ""} ${over ? "over" : ""}"><i style="--w:${Math.min(100, pct).toFixed(1)}%"></i></div>
      <div class="meter-note">${fmtNum(side.peakPssMb, 1)} MB peak, ${fmtNum(pct, 0)}% of limit</div>
    </div>`;
  };
  el.innerHTML = `<div class="tier-row head"><div>Memory</div><div>@pdfs/lambda-pdf</div><div>Puppeteer + Chromium</div></div>` +
    report.lambdaTiers.map((t) => `<div class="tier-row"><div class="tier-mem">${t.memoryMb} MB<small>${fmtNum(t.vcpuEquivalent, 2)} vCPU</small></div><div>${cell(t.lambdaPdf, t.memoryMb, true)}</div><div>${cell(t.chromium, t.memoryMb, false)}</div></div>`).join("");
}

function renderWorkloadTable(list, el) {
  if (!el) return;
  el.innerHTML = list.map((w) => {
    const name = w.repo ? `<a href="${escHtml(safeUrl(w.repo.repoUrl))}" target="_blank" rel="noopener noreferrer">${escHtml(w.repo.repoName)}</a>` : `Tier ${w.tier}: ${escHtml(w.name)}`;
    const warmWin = w.speedupWarm >= 1;
    const coldWin = w.speedupCold >= 1;
    return `<tr><td class="cell-name">${name}<span class="cell-sub">${escHtml(w.category)}</span></td>
      <td class="num">${w.lambdaPdf.pdf.pages} / ${w.chromium.pdf.pages}</td>
      <td class="num">${fmtNum(w.lambdaPdf.warmP50Ms, 1)}</td>
      <td class="num">${fmtNum(w.chromium.warmP50Ms, 1)}</td>
      <td class="num ${warmWin ? "cell-win" : "cell-loss"}">${warmWin ? fmtX(w.speedupWarm) : `${fmtX(1 / w.speedupWarm)} slower`}</td>
      <td class="num">${fmtNum(w.lambdaPdf.coldStartMs, 0)}</td>
      <td class="num">${fmtNum(w.chromium.coldStartMs, 0)}</td>
      <td class="num ${coldWin ? "cell-win" : "cell-loss"}">${coldWin ? fmtX(w.speedupCold) : `${fmtX(1 / w.speedupCold)} slower`}</td>
      <td class="num">${fmtNum(w.lambdaPdf.peakPssMb, 0)} / ${fmtNum(w.chromium.peakPssMb, 0)}</td>
      <td class="num">${fmtNum(w.lambdaPdf.pdf.sizeKb, 0)} / ${fmtNum(w.chromium.pdf.sizeKb, 0)}</td>
      <td class="num">${fmtNum(w.comparison.textJaccard, 3)}</td>
      <td class="num">${fmtNum(w.comparison.visualSsim, 3)}</td></tr>`;
  }).join("");
}

function renderDiffHtml(diffText) {
  return String(diffText ?? "").split("\n").map((line) => {
    const e = escHtml(line);
    if (line.startsWith("+") && !line.startsWith("+++")) return `<span class="diff-line diff-add">${e}</span>`;
    if (line.startsWith("-") && !line.startsWith("---")) return `<span class="diff-line diff-del">${e}</span>`;
    if (line.startsWith("@@") || line.startsWith("---") || line.startsWith("+++")) return `<span class="diff-line diff-meta">${e}</span>`;
    return `<span class="diff-line">${e}</span>`;
  }).join("\n");
}

function renderCases(report) {
  const el = document.getElementById("cases");
  if (!el) return;
  el.innerHTML = report.migratedRepos.map((r, i) => {
    const b = r.benchmark;
    const warmWin = b.speedupWarm >= 1;
    const coldWin = b.speedupCold >= 1;
    const codeId = `case-diff-${i}`;
    return `<article class="case" id="case-${escHtml(r.id)}">
      <div class="case-head">
        <div><h3><a href="${escHtml(safeUrl(r.repoUrl))}" target="_blank" rel="noopener noreferrer">${escHtml(r.repoName)}</a></h3>
        <div class="case-domain">${escHtml(r.domain)}</div></div>
        <div class="case-badges">
          <span class="badge">★ ${fmtInt(r.stars)}</span>
          <span class="badge">${escHtml(r.license)}</span>
          <span class="badge">${fmtInt(r.linesChanged)} lines changed</span>
        </div>
      </div>
      <div class="case-body">
        <div class="case-info">
          <div class="cmp-stats">
            <div class="cmp-stat"><div class="k">Warm p50</div><div class="v ${warmWin ? "win" : ""}">${fmtNum(b.lambdaPdf.warmP50Ms, 1)} vs ${fmtNum(b.chromium.warmP50Ms, 1)} ms</div></div>
            <div class="cmp-stat"><div class="k">Warm result</div><div class="v ${warmWin ? "win" : ""}">${warmWin ? `${fmtX(b.speedupWarm)} faster` : `Puppeteer ${fmtX(1 / b.speedupWarm)} faster`}</div></div>
            <div class="cmp-stat"><div class="k">Cold start</div><div class="v ${coldWin ? "win" : ""}">${coldWin ? `${fmtX(b.speedupCold)} faster` : `${fmtX(1 / b.speedupCold)} slower`}</div></div>
            <div class="cmp-stat"><div class="k">Bundle</div><div class="v win">${fmtNum(r.originalBundleMb, 0)} → ${fmtNum(r.migratedBundleMb, 2)} MB</div></div>
          </div>
          <div class="case-deps">
            <div><span class="lbl">Before</span>${r.originalDeps.map((d) => `<span class="dep del">${escHtml(d)}</span>`).join(" ")}</div>
            <div><span class="lbl">After</span>${r.migratedDeps.map((d) => `<span class="dep ${d === "@pdfs/lambda-pdf" ? "add" : ""}">${escHtml(d)}</span>`).join(" ")}</div>
          </div>
          <p>${escHtml(r.migrationNotes)}</p>
          <p class="tbl-note">Text Jaccard ${fmtNum(b.comparison.textJaccard, 3)}, visual SSIM ${fmtNum(b.comparison.visualSsim, 3)}, ${b.lambdaPdf.pdf.pages} / ${b.chromium.pdf.pages} pages.</p>
        </div>
        <div class="case-diff"><div class="code-card"><div class="code-card-header"><span>migration diff</span><button class="copy-btn" type="button" data-copy-target="${codeId}">Copy</button></div><pre><code id="${codeId}">${renderDiffHtml(r.diffSnippet)}</code></pre></div></div>
      </div>
    </article>`;
  }).join("");
}

/* ------------------------------------------------------------------------ */
/* Calculator                                                               */
/* ------------------------------------------------------------------------ */

const VOL_MIN_LOG = 3; // 1,000
const VOL_MAX_LOG = 8; // 100,000,000

function sliderToVolume(v) {
  const t = Number(v) / 1000;
  const raw = Math.pow(10, VOL_MIN_LOG + t * (VOL_MAX_LOG - VOL_MIN_LOG));
  const p = Math.pow(10, Math.max(0, Math.floor(Math.log10(raw)) - 1));
  return Math.round(raw / p) * p;
}
function volumeToSlider(vol) {
  return Math.round(((Math.log10(vol) - VOL_MIN_LOG) / (VOL_MAX_LOG - VOL_MIN_LOG)) * 1000);
}
function fmtVolume(v) {
  if (v >= 1e6) return `${fmtNum(v / 1e6, v % 1e6 === 0 ? 0 : 1)}M`;
  if (v >= 1e3) return `${fmtNum(v / 1e3, v % 1e3 === 0 ? 0 : 1)}k`;
  return fmtInt(v);
}

function setupCalculator(root, report) {
  if (!root) return;
  const q = (sel) => root.querySelector(sel);
  const qa = (sel) => Array.from(root.querySelectorAll(sel));
  const s = {
    workloadId: "tier2-business-invoice",
    volume: 1_000_000,
    coldRatio: report.pricingAssumptions.defaultColdStartRatio,
    initBilling: report.pricingAssumptions.awsIncludesInitBilling,
    arch: "arm64",
    memMb: 256,
    mode: "container",
  };

  const sel = q('[data-c="workload"]');
  if (sel) {
    const opt = (w) => `<option value="${escHtml(w.id)}">${escHtml(w.repo ? w.repo.repoName : `Tier ${w.tier}: ${w.name}`)}</option>`;
    sel.innerHTML = `<optgroup label="Complexity tiers">${report.complexityWorkloads.map(opt).join("")}</optgroup><optgroup label="Migrated public repos">${allWorkloads(report).filter((w) => w.repo).map(opt).join("")}</optgroup>`;
    sel.value = s.workloadId;
    sel.addEventListener("change", () => { s.workloadId = sel.value; update(); });
  }
  const vol = q('[data-c="volume"]');
  if (vol) {
    vol.value = String(volumeToSlider(s.volume));
    vol.addEventListener("input", () => { s.volume = sliderToVolume(vol.value); update(); });
  }
  qa("[data-volume]").forEach((b) => b.addEventListener("click", () => {
    s.volume = Number(b.dataset.volume);
    if (vol) vol.value = String(volumeToSlider(s.volume));
    update();
  }));
  const cold = q('[data-c="cold"]');
  if (cold) {
    cold.value = String(s.coldRatio * 100);
    cold.addEventListener("input", () => { s.coldRatio = Number(cold.value) / 100; update(); });
  }
  const init = q('[data-c="init"]');
  if (init) {
    init.checked = s.initBilling;
    init.addEventListener("change", () => { s.initBilling = init.checked; update(); });
  }
  const pillGroup = (attr, key, cast) => {
    qa(`[${attr}]`).forEach((b) => b.addEventListener("click", () => {
      s[key] = cast(b.getAttribute(attr));
      update();
    }));
  };
  pillGroup("data-arch", "arch", String);
  pillGroup("data-mem", "memMb", Number);
  pillGroup("data-mode", "mode", String);

  const fx = q('[data-c="fx"]');
  const fxReset = q('[data-c="fx-reset"]');
  if (fx) {
    fx.addEventListener("input", () => {
      const v = Number(String(fx.value).replace(",", "."));
      if (activeCode() !== "USD" && Number.isFinite(v) && v > 0) {
        state.fxOverride[activeCode()] = v;
        state.calcs.forEach((fn) => fn(fx));
      }
    });
  }
  if (fxReset) {
    fxReset.addEventListener("click", () => {
      delete state.fxOverride[activeCode()];
      state.calcs.forEach((fn) => fn());
    });
  }

  function calcRate() {
    const code = activeCode();
    return state.fxOverride[code] ?? activeRate();
  }

  function update(skipFxInput) {
    const code = activeCode();
    const rate = calcRate();
    const m = (usd) => fmtMoney(usd, { rate });
    const res = calcScenario(report, s);
    const lp = res.lines[0];
    const baselineId = s.mode === "sparticuz" ? "puppeteer-sparticuz" : "puppeteer";
    const base = res.lines.find((l) => l.id === baselineId);

    qa("[data-volume]").forEach((b) => b.setAttribute("aria-pressed", Number(b.dataset.volume) === s.volume ? "true" : "false"));
    qa("[data-arch]").forEach((b) => b.setAttribute("aria-pressed", b.dataset.arch === s.arch ? "true" : "false"));
    qa("[data-mem]").forEach((b) => b.setAttribute("aria-pressed", Number(b.dataset.mem) === s.memMb ? "true" : "false"));
    qa("[data-mode]").forEach((b) => b.setAttribute("aria-pressed", b.dataset.mode === s.mode ? "true" : "false"));
    const set = (key, text) => { const el = q(`[data-o="${key}"]`); if (el) el.textContent = text; };
    set("volume", `${fmtInt(s.volume)} PDFs / month`);
    set("cold", `${fmtNum(s.coldRatio * 100, 1)}%`);
    set("init", s.initBilling ? "INIT duration billed" : "INIT not billed: every request billed at warm p50");
    set("monthly", m(lp.usd));
    set("annual", m(lp.usd * 12));
    set("per1k", m((lp.usd / s.volume) * 1000));
    set("per1m", m((lp.usd / s.volume) * 1_000_000));
    const saveAnnual = (base.usd - lp.usd) * 12;
    const savePct = base.usd > 0 ? (1 - lp.usd / base.usd) * 100 : 0;
    set("headline", m(saveAnnual));
    set("headline-k", `Annual savings vs ${base.name}`);
    set("headline-d", `${fmtPct(savePct)} lower bill: ${m(lp.usd)} vs ${m(base.usd)} per month at ${fmtVolume(s.volume)} PDFs.`);

    const rowsEl = q('[data-o="rows"]');
    if (rowsEl) {
      const vals = res.lines.map((l) => l.usd).filter((v) => v > 0);
      const lo = Math.log10(Math.min(...vals) / 2);
      const hi = Math.log10(Math.max(...vals));
      const pct = (v) => Math.max(2, Math.min(100, ((Math.log10(Math.max(v, 1e-9)) - lo) / (hi - lo)) * 100));
      rowsEl.innerHTML = res.lines.map((l) => {
        const isLp = l.kind === "lp";
        const save = (l.usd - lp.usd) * 12;
        const savePctRow = (1 - lp.usd / l.usd) * 100;
        return `<div class="calc-row ${isLp ? "is-lp" : ""} ${l.kind === "saas" ? "is-saas" : ""}">
          <div class="calc-row-name">${escHtml(l.name)}<small>${escHtml(l.sub)}</small></div>
          <div class="calc-row-vals">${escHtml(m(l.usd))} / mo<span class="save">${isLp ? "your bill" : `save ${escHtml(m(save))} / yr (${fmtPct(savePctRow)})`}</span></div>
          <div class="calc-row-bar" aria-hidden="true"><i style="--w:${pct(l.usd).toFixed(1)}%"></i></div>
        </div>`;
      }).join("");
    }

    if (fx) {
      const isUsd = code === "USD";
      fx.disabled = isUsd;
      if (skipFxInput !== fx) fx.value = isUsd ? "1" : String(rate);
      const lab = q('[data-o="fx-label"]');
      if (lab) lab.textContent = `1 USD = ? ${code}`;
      const ref = rateInfo(code);
      set("fx-note", isUsd
        ? "Switch to EUR or BRL in the top bar to enter today's exchange rate."
        : state.fxOverride[code] !== undefined
        ? `Custom rate in use. Reference rate: ${fmtNum(ref.rateFromUsd, 2)} (as of ${ref.asOf}).`
        : `Reference rate from results.json, as of ${ref ? ref.asOf : ""}.`);
      if (fxReset) fxReset.disabled = isUsd || state.fxOverride[code] === undefined;
    }

    const audit = q('[data-o="audit"]');
    if (audit) audit.innerHTML = auditText(report, res, s, base, rate, code);
  }

  state.calcs.push(update);
  update();
}

function auditText(report, res, s, base, rate, code) {
  const P = report.pricingAssumptions;
  const w = res.workload;
  const usd = (v, d = 6, min = 0) => `$${v.toLocaleString("en-US", { minimumFractionDigits: min, maximumFractionDigits: d })}`;
  const block = (line) => {
    const d = line.detail;
    const lines = [
      `<span class="hl">${escHtml(line.name)}</span>  ${d.memMb} MB ${d.arch}`,
      `  billed warm   = ceil(${fmtNum(d.warmMs, 2)} ms) = ${d.warmBilledMs} ms`,
      `  billed cold   = ceil(${fmtNum(d.coldMs, 2)} ms) = ${d.coldBilledMs} ms`,
      s.initBilling
        ? `  blended       = (1 − ${fmtNum(d.r, 3)}) × ${fmtNum(d.warmBilledMs / 1000, 3)} s + ${fmtNum(d.r, 3)} × ${fmtNum(d.coldBilledMs / 1000, 3)} s = ${fmtNum(d.blendedSec, 5)} s`
        : `  blended       = ${fmtNum(d.blendedSec, 5)} s (INIT not billed: warm duration only)`,
      `  GB-seconds    = (${d.memMb} / 1024) × ${fmtNum(d.blendedSec, 5)} s × ${fmtInt(s.volume)} = ${fmtNum(d.gbSeconds, 1)} GB-s`,
      `  compute       = ${fmtNum(d.gbSeconds, 1)} GB-s × ${usd(d.rate, 10)} = ${usd(d.computeUsd, 4)}`,
      `  requests      = ${fmtInt(s.volume)} / 1,000,000 × ${usd(P.awsRequestsPer1MUsd, 2, 2)} = ${usd(d.requestUsd, 4, 2)}`,
      `  monthly       = <span class="hl">${usd(line.usd, 4)}</span>${code !== "USD" ? ` × ${rate} = ${escHtml(fmtCurrencyValue(line.usd * rate, code))}` : ""}`,
    ];
    return lines.join("\n");
  };
  const header = `Workload: ${escHtml(w.repo ? w.repo.repoName : `Tier ${w.tier}: ${w.name}`)}\nVolume: ${fmtInt(s.volume)} PDFs / month, cold-start ratio r = ${fmtNum(s.coldRatio * 100, 1)}%\nRates: x86_64 ${usd(P.awsX86PerGbSecUsd, 10)} / GB-s, arm64 ${usd(P.awsArm64PerGbSecUsd, 10)} / GB-s, ${usd(P.awsRequestsPer1MUsd, 2, 2)} per 1M requests\n`;
  const saas = res.lines.filter((l) => l.kind === "saas").map((l) => `  ${escHtml(l.name.padEnd(12))} = ${fmtInt(s.volume)} / 1,000,000 × ${usd(findCompetitor(report, l.id).usdPer1MPdfs, 2, 2)} = ${usd(l.usd, 2, 2)}`).join("\n");
  const pwNote = `Playwright per-workload timings = Puppeteer timings × ${fmtNum(res.pwWarmRatio, 3)} (warm) and × ${fmtNum(res.pwColdRatio, 3)} (cold), the measured Playwright/Puppeteer p50 ratios.`;
  return `${header}\n${block(res.lines[0])}\n\n${block(base)}\n\nManaged SaaS (published per-PDF price):\n${saas}\n\n${pwNote}`;
}

/* ------------------------------------------------------------------------ */
/* Comparator                                                               */
/* ------------------------------------------------------------------------ */

function setupComparator(root, report) {
  if (!root) return;
  const list = allWorkloads(report);
  const st = { id: list[0].id, filter: "all", view: "all" };
  const pillsEl = root.querySelector("[data-cmp-workloads]");
  const metaEl = root.querySelector("[data-cmp-meta]");
  const gridEl = root.querySelector("[data-cmp-grid]");

  const filtered = () => list.filter((w) => st.filter === "all" || (st.filter === "repos" ? !!w.repo : !w.repo));
  const short = (w) => (w.repo ? w.repo.repoName.split("/")[0] : `T${w.tier} ${w.name.split(" ").slice(0, 2).join(" ")}`);

  function renderPills() {
    const items = filtered();
    if (!items.some((w) => w.id === st.id)) st.id = items[0].id;
    pillsEl.innerHTML = items.map((w) => `<button class="pill" type="button" data-cmp-id="${escHtml(w.id)}" aria-pressed="${w.id === st.id}">${escHtml(short(w))}</button>`).join("");
  }

  function render() {
    root.querySelectorAll("[data-cmp-filter]").forEach((b) => b.setAttribute("aria-pressed", b.dataset.cmpFilter === st.filter ? "true" : "false"));
    root.querySelectorAll("[data-cmp-view]").forEach((b) => b.setAttribute("aria-pressed", b.dataset.cmpView === st.view ? "true" : "false"));
    renderPills();
    const w = list.find((x) => x.id === st.id);
    const warmWin = w.speedupWarm >= 1;
    const coldWin = w.speedupCold >= 1;
    const title = w.repo ? w.repo.repoName : `Tier ${w.tier}: ${w.name}`;
    metaEl.innerHTML = `<h3>${escHtml(title)}</h3><p>${escHtml(w.description)}</p>
      <div class="cmp-stats">
        <div class="cmp-stat"><div class="k">Warm p50, λ / P</div><div class="v ${warmWin ? "win" : ""}">${fmtNum(w.lambdaPdf.warmP50Ms, 1)} / ${fmtNum(w.chromium.warmP50Ms, 1)} ms</div></div>
        <div class="cmp-stat"><div class="k">Warm result</div><div class="v ${warmWin ? "win" : ""}">${warmWin ? `${fmtX(w.speedupWarm)} faster` : `Puppeteer ${fmtX(1 / w.speedupWarm)} faster`}</div></div>
        <div class="cmp-stat"><div class="k">Cold result</div><div class="v ${coldWin ? "win" : ""}">${coldWin ? `${fmtX(w.speedupCold)} faster` : `Puppeteer ${fmtX(1 / w.speedupCold)} faster`}</div></div>
        <div class="cmp-stat"><div class="k">Pages</div><div class="v">${w.lambdaPdf.pdf.pages} / ${w.chromium.pdf.pages}${w.comparison.pageCountMatch ? " ✓" : ""}</div></div>
        <div class="cmp-stat"><div class="k">Text Jaccard</div><div class="v">${fmtNum(w.comparison.textJaccard, 3)}</div></div>
        <div class="cmp-stat"><div class="k">Visual SSIM</div><div class="v">${fmtNum(w.comparison.visualSsim, 3)}</div></div>
      </div>`;
    const card = (cls, head, meta, src, alt) => `<figure class="cmp-card ${cls}" style="margin:0"><div class="cmp-card-head"><span>${escHtml(head)}</span><span class="mono">${escHtml(meta)}</span></div>
      <button class="zoom-btn" type="button" data-zoom-src="${escHtml(src)}" data-zoom-title="${escHtml(`${title}: ${head}`)}" aria-label="Zoom: ${escHtml(head)}"><img src="${escHtml(src)}" alt="${escHtml(alt)}" loading="lazy" decoding="async"></button></figure>`;
    const lpCard = card("lp", "@pdfs/lambda-pdf", `${fmtNum(w.lambdaPdf.warmP50Ms, 1)} ms, ${fmtNum(w.lambdaPdf.pdf.sizeKb, 0)} KB`, assetSrc(w.comparison.previewLambdaPdf), `${title}, page 1 rendered by @pdfs/lambda-pdf`);
    const crCard = card("pptr", "Puppeteer (pptr.dev)", `${fmtNum(w.chromium.warmP50Ms, 1)} ms, ${fmtNum(w.chromium.pdf.sizeKb, 0)} KB`, assetSrc(w.comparison.previewChromium), `${title}, page 1 rendered by Puppeteer and Chromium`);
    const dfCard = card("diff", "Pixel diff", `SSIM ${fmtNum(w.comparison.visualSsim, 3)}`, assetSrc(w.comparison.previewDiff), `${title}, pixel difference between the two renders`);
    const cards = st.view === "side" ? [lpCard, crCard] : st.view === "diff" ? [dfCard] : [lpCard, crCard, dfCard];
    gridEl.className = `cmp-grid n${cards.length}`;
    gridEl.innerHTML = cards.join("");
  }

  root.addEventListener("click", (e) => {
    const t = e.target.closest("button");
    if (!t || !root.contains(t)) return;
    if (t.dataset.cmpId) { st.id = t.dataset.cmpId; render(); }
    else if (t.dataset.cmpFilter) { st.filter = t.dataset.cmpFilter; render(); }
    else if (t.dataset.cmpView) { st.view = t.dataset.cmpView; render(); }
  });
  render();
}

/* ------------------------------------------------------------------------ */
/* UI behaviors (no data needed)                                            */
/* ------------------------------------------------------------------------ */

function setupNav() {
  const btn = document.getElementById("nav-toggle");
  const links = document.getElementById("primary-nav");
  if (!btn || !links) return;
  btn.addEventListener("click", () => {
    const open = links.classList.toggle("open");
    btn.setAttribute("aria-expanded", open ? "true" : "false");
  });
}

function setupCopyButtons() {
  document.addEventListener("click", async (e) => {
    const btn = e.target.closest("[data-copy-target]");
    if (!btn) return;
    const target = document.getElementById(btn.dataset.copyTarget);
    if (!target) return;
    const text = target.innerText.replace(/ /g, " ");
    const original = btn.textContent;
    try {
      await navigator.clipboard.writeText(text);
      btn.textContent = "Copied";
    } catch {
      const range = document.createRange();
      range.selectNodeContents(target);
      const sel = window.getSelection();
      sel.removeAllRanges();
      sel.addRange(range);
      btn.textContent = "Press Ctrl+C";
    }
    btn.classList.add("copied");
    setTimeout(() => {
      btn.textContent = original;
      btn.classList.remove("copied");
    }, 1600);
  });
}

function setupInstallTabs() {
  const text = document.getElementById("install-cmd-text");
  const tabs = document.querySelectorAll("[data-install-pm]");
  tabs.forEach((tab) => tab.addEventListener("click", () => {
    tabs.forEach((t) => t.setAttribute("aria-selected", t === tab ? "true" : "false"));
    if (text) text.textContent = INSTALL_COMMANDS[tab.dataset.installPm] || INSTALL_COMMANDS.deno;
  }));
}

function setupTabs() {
  document.querySelectorAll("[data-tabs]").forEach((group) => {
    const tabs = Array.from(group.querySelectorAll('[role="tab"]'));
    const select = (tab) => {
      tabs.forEach((t) => {
        const on = t === tab;
        t.setAttribute("aria-selected", on ? "true" : "false");
        t.tabIndex = on ? 0 : -1;
        const panel = document.getElementById(t.getAttribute("aria-controls"));
        if (panel) panel.hidden = !on;
      });
    };
    tabs.forEach((tab, i) => {
      tab.addEventListener("click", () => select(tab));
      tab.addEventListener("keydown", (e) => {
        let n = -1;
        if (e.key === "ArrowRight") n = (i + 1) % tabs.length;
        if (e.key === "ArrowLeft") n = (i - 1 + tabs.length) % tabs.length;
        if (n >= 0) { e.preventDefault(); select(tabs[n]); tabs[n].focus(); }
      });
    });
  });
}

function setupMetricToggles(report) {
  document.querySelectorAll("[data-metric-toggle]").forEach((group) => {
    const target = document.getElementById(group.dataset.metricToggle);
    if (!target) return;
    group.querySelectorAll("[data-metric]").forEach((b) => b.addEventListener("click", () => {
      target.dataset.metric = b.dataset.metric;
      group.querySelectorAll("[data-metric]").forEach((x) => x.setAttribute("aria-pressed", x === b ? "true" : "false"));
      const entry = state.charts.find((c) => c.el === target);
      if (entry) drawChart(entry);
    }));
  });
}

function setupLightbox() {
  const box = document.getElementById("lightbox");
  if (!box) return;
  const img = document.getElementById("lightbox-img");
  const title = document.getElementById("lightbox-title");
  const close = document.getElementById("lightbox-close");
  let opener = null;
  const hide = () => {
    box.hidden = true;
    img.removeAttribute("src");
    document.body.style.overflow = "";
    if (opener) opener.focus();
  };
  document.addEventListener("click", (e) => {
    const btn = e.target.closest("[data-zoom-src]");
    if (btn) {
      opener = btn;
      img.src = btn.dataset.zoomSrc;
      img.alt = btn.dataset.zoomTitle || "";
      title.textContent = btn.dataset.zoomTitle || "Preview";
      box.hidden = false;
      document.body.style.overflow = "hidden";
      close.focus();
      return;
    }
    if (e.target === box) hide();
  });
  close.addEventListener("click", hide);
  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && !box.hidden) hide();
  });
}

function setupTooltip() {
  const tip = document.createElement("div");
  tip.className = "viz-tip";
  tip.hidden = true;
  tip.setAttribute("role", "status");
  document.body.appendChild(tip);
  let current = null;
  const place = (x, y) => {
    const r = tip.getBoundingClientRect();
    let left = x + 14;
    let top = y + 14;
    if (left + r.width > window.innerWidth - 8) left = x - r.width - 14;
    if (top + r.height > window.innerHeight - 8) top = y - r.height - 14;
    tip.style.left = `${Math.max(8, left)}px`;
    tip.style.top = `${Math.max(8, top)}px`;
  };
  document.addEventListener("pointermove", (e) => {
    const el = e.target.closest && e.target.closest("[data-tip]");
    if (!el) {
      if (current) { tip.hidden = true; current = null; }
      return;
    }
    if (el !== current) {
      current = el;
      tip.textContent = el.getAttribute("data-tip");
      tip.hidden = false;
    }
    place(e.clientX, e.clientY);
  });
  document.addEventListener("scroll", () => { tip.hidden = true; current = null; }, { passive: true });
}

function setupDocsToc() {
  const links = Array.from(document.querySelectorAll(".docs-toc a[href^='#']"));
  if (!links.length || typeof IntersectionObserver !== "function") return;
  const map = new Map(links.map((a) => [a.getAttribute("href").slice(1), a]));
  const obs = new IntersectionObserver((entries) => {
    entries.forEach((en) => {
      if (en.isIntersecting) {
        links.forEach((a) => a.classList.remove("active"));
        const a = map.get(en.target.id);
        if (a) a.classList.add("active");
      }
    });
  }, { rootMargin: "-20% 0px -70% 0px" });
  map.forEach((_, id) => { const s = document.getElementById(id); if (s) obs.observe(s); });
}

function showDataError(message) {
  document.querySelectorAll("[data-error-slot]").forEach((slot) => {
    slot.hidden = false;
    slot.textContent = `Live benchmark data didn't load (${message}). The figures shown are the published snapshot; reload the page or open data/results.json directly.`;
  });
}

/* ------------------------------------------------------------------------ */
/* Boot                                                                     */
/* ------------------------------------------------------------------------ */

function hydrate(report) {
  state.report = report;
  state.rates = Object.fromEntries(report.currencyRates.map((c) => [c.code, c]));
  state.facts = buildFacts(report);
  applyBindings();

  const tiers = report.complexityWorkloads;
  const repos = allWorkloads(report).filter((w) => w.repo);

  registerChart(document.getElementById("chart-economics"), (w) => chartEconomics(report, w));
  registerChart(document.getElementById("chart-package"), (w) => chartPackage(report, w));
  registerChart(document.getElementById("chart-cold"), (w) => chartColdStarts(report, w));
  registerChart(document.getElementById("chart-warm"), (w) => chartWarmLatency(report, w));
  registerChart(document.getElementById("chart-sparks"), (w) => renderSparks(report, w));
  const tierChart = document.getElementById("chart-tiers");
  registerChart(tierChart, (w) => chartWorkloads(tiers, tierChart.dataset.metric || "warm", w));
  const repoChart = document.getElementById("chart-repos");
  registerChart(repoChart, (w) => chartWorkloads(repos, repoChart.dataset.metric || "warm", w));
  setupMetricToggles(report);

  renderCompetitorTable(report, document.getElementById("tbl-economics"), "economics");
  renderCompetitorTable(report, document.getElementById("tbl-competitors"), "full");
  renderEnv(report);
  renderColdTable(report);
  renderWarmTable(report);
  renderTierMatrix(report);
  renderWorkloadTable(tiers, document.getElementById("tbl-tiers"));
  renderWorkloadTable(repos, document.getElementById("tbl-repos"));
  renderCases(report);

  document.querySelectorAll("[data-calc]").forEach((root) => setupCalculator(root, report));
  document.querySelectorAll("[data-comparator]").forEach((root) => setupComparator(root, report));

  applyCurrency();
}

function init() {
  setupNav();
  setupCurrencySwitch();
  setupCopyButtons();
  setupInstallTabs();
  setupTabs();
  setupLightbox();
  setupTooltip();
  setupDocsToc();

  fetch(DATA_URL, { cache: "no-cache" })
    .then((res) => {
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      return res.json();
    })
    .then(hydrate)
    .catch((err) => {
      console.error(err);
      showDataError(err && err.message ? err.message : "network error");
    });
}

if (typeof document !== "undefined") {
  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", init);
  else init();
} else if (typeof globalThis !== "undefined") {
  // Exposed for the offline verification script (node), never used in the browser.
  globalThis.__lambdaPdfSite = { lambdaCost, calcScenario, buildFacts, fmtCurrencyValue, fmtX, fmtPct, coldPhases, state };
}
