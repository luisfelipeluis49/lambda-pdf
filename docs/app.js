// @pdfs/lambda-pdf GitHub Pages client app (zero dependencies, ESM).
// Dynamically hydrates KPIs, AWS Lambda cost calculator, SVG charts,
// visual PNG comparators, and migrated repository case studies from ./data/results.json.

const X86_RATE_USD_PER_GB_SEC = 0.0000166667;
const ARM_RATE_USD_PER_GB_SEC = 0.0000133334;
const REQUEST_USD_PER_1M = 0.2;

const INSTALL_COMMANDS = {
  deno: "deno add jsr:@pdfs/lambda-pdf",
  node: "npx jsr add @pdfs/lambda-pdf",
  pnpm: "pnpm dlx jsr add @pdfs/lambda-pdf",
  bun: "bunx jsr add @pdfs/lambda-pdf",
};

/** Escapes text for safe HTML interpolation. */
function escHtml(value) {
  return String(value ?? "")
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;")
    .replaceAll("'", "&#39;");
}

/** Validates URLs so only http(s) or relative paths are placed into href/src. */
function safeUrl(raw) {
  const s = String(raw ?? "").trim();
  if (!s) return "#";
  if (s.startsWith("https://") || s.startsWith("http://")) return s;
  if (s.startsWith("./") || s.startsWith("/") || /^[a-zA-Z0-9._-]+(\/[a-zA-Z0-9._-]+)*$/.test(s)) {
    return s;
  }
  return "#";
}

function assetSrc(path) {
  const s = String(path ?? "").trim();
  if (!s) return "";
  if (s.startsWith("http://") || s.startsWith("https://") || s.startsWith("./") || s.startsWith("/")) {
    return safeUrl(s);
  }
  return safeUrl(`./${s}`);
}

function fmtNum(n, digits = 1) {
  if (!Number.isFinite(n)) return "—";
  return n.toLocaleString("en-US", {
    minimumFractionDigits: digits,
    maximumFractionDigits: digits,
  });
}

function fmtInt(n) {
  if (!Number.isFinite(n)) return "—";
  return Math.round(n).toLocaleString("en-US");
}

function fmtUsd(n) {
  if (!Number.isFinite(n)) return "—";
  const digits = Math.abs(n) >= 100 ? 0 : 2;
  return "$" + n.toLocaleString("en-US", {
    minimumFractionDigits: digits,
    maximumFractionDigits: digits,
  });
}

function fmtPct(ratio) {
  if (!Number.isFinite(ratio)) return "—";
  const pct = ratio <= 1 ? ratio * 100 : ratio;
  return `${fmtNum(pct, 1)}%`;
}

function fmtEngineLabel(engine) {
  switch (engine) {
    case "lambda-pdf-deno":
      return "lambda-pdf (Deno)";
    case "lambda-pdf-node":
      return "lambda-pdf (Node.js)";
    case "lambda-pdf":
      return "@pdfs/lambda-pdf";
    case "chromium":
      return "Headless Chromium";
    default:
      return String(engine);
  }
}

/** Exact AWS Lambda cost formula matching benchmarks/cost_model.ts (1 ms billing). */
function computeLambdaCostUsd(memoryMb, durationMs, arch, volume) {
  const rate = arch === "arm64" ? ARM_RATE_USD_PER_GB_SEC : X86_RATE_USD_PER_GB_SEC;
  const billedSec = Math.ceil(Math.max(1, durationMs)) / 1000;
  const gbSeconds = (memoryMb / 1024) * billedSec * volume;
  const requestCost = (volume / 1_000_000) * REQUEST_USD_PER_1M;
  return requestCost + gbSeconds * rate;
}

/** Renders syntax-highlighted unified diff lines safely. */
function renderDiffHtml(diffText) {
  return String(diffText ?? "")
    .split("\n")
    .map((line) => {
      const escaped = escHtml(line);
      if (line.startsWith("+") && !line.startsWith("+++")) {
        return `<span class="diff-line diff-add">${escaped}</span>`;
      }
      if (line.startsWith("-") && !line.startsWith("---")) {
        return `<span class="diff-line diff-del">${escaped}</span>`;
      }
      if (line.startsWith("@@") || line.startsWith("diff ") || line.startsWith("index ") || line.startsWith("---") || line.startsWith("+++")) {
        return `<span class="diff-line diff-meta">${escaped}</span>`;
      }
      return `<span class="diff-line">${escaped}</span>`;
    })
    .join("\n");
}

function buildMetricBadges(w) {
  const lp = w.lambdaPdf;
  const cr = w.chromium;
  const memPct = cr.peakPssMb > 0 ? (1 - lp.peakPssMb / cr.peakPssMb) * 100 : 0;
  const pageMatch = w.comparison.pageCountMatch;
  const warmFast = w.speedupWarm >= 1;
  const coldFast = w.speedupCold >= 1;
  const memLabel = memPct >= 0.5
    ? `${fmtNum(memPct, 0)}% less`
    : memPct <= -0.5
    ? `${fmtNum(Math.abs(memPct), 0)}% higher`
    : "parity";
  return [
    `<span class="metric-badge ${warmFast ? "win" : "lose"}">Warm ${escHtml(fmtNum(w.speedupWarm, 2))}×${warmFast ? " faster" : ""}</span>`,
    `<span class="metric-badge ${coldFast ? "win" : "info"}">Cold ${escHtml(fmtNum(w.speedupCold, 2))}×${coldFast ? " faster" : ""}</span>`,
    `<span class="metric-badge ${memPct >= 0.5 ? "win" : "info"}">${escHtml(fmtNum(lp.peakPssMb, 0))} MB vs ${escHtml(fmtNum(cr.peakPssMb, 0))} MB PSS (${escHtml(memLabel)})</span>`,
    `<span class="metric-badge info">${escHtml(fmtNum(lp.pdf.sizeKb, 1))} KB vs ${escHtml(fmtNum(cr.pdf.sizeKb, 1))} KB PDF</span>`,
    `<span class="metric-badge ${pageMatch ? "win" : "lose"}">${escHtml(lp.pdf.pages)} / ${escHtml(cr.pdf.pages)} pages ${pageMatch ? "match" : "diff"}</span>`,
    `<span class="metric-badge info">Text Jaccard ${escHtml(fmtPct(w.comparison.textJaccard))}</span>`,
    `<span class="metric-badge info">Visual SSIM ${escHtml(fmtNum(w.comparison.visualSsim, 3))}</span>`,
  ].join("");
}

function buildPreviewCards(w, mode = "all") {
  const lpSrc = assetSrc(w.comparison.previewLambdaPdf);
  const crSrc = assetSrc(w.comparison.previewChromium);
  const diffSrc = assetSrc(w.comparison.previewDiff);
  const titleBase = escHtml(w.name);

  const lpCard = `
    <div class="preview-card">
      <div class="preview-card-head">
        <span>@pdfs/lambda-pdf</span>
        <span style="color:var(--win);">${escHtml(fmtNum(w.lambdaPdf.warmP50Ms, 1))} ms · ${escHtml(w.lambdaPdf.pdf.pages)}p</span>
      </div>
      <button class="preview-img-btn" type="button" data-zoom-src="${escHtml(lpSrc)}" data-zoom-title="${titleBase} — @pdfs/lambda-pdf">
        <img src="${escHtml(lpSrc)}" alt="${titleBase} rendered by @pdfs/lambda-pdf" loading="lazy">
      </button>
    </div>`;

  const crCard = `
    <div class="preview-card">
      <div class="preview-card-head">
        <span>Headless Chromium</span>
        <span style="color:var(--ink-muted);">${escHtml(fmtNum(w.chromium.warmP50Ms, 1))} ms · ${escHtml(w.chromium.pdf.pages)}p</span>
      </div>
      <button class="preview-img-btn" type="button" data-zoom-src="${escHtml(crSrc)}" data-zoom-title="${titleBase} — Headless Chromium">
        <img src="${escHtml(crSrc)}" alt="${titleBase} rendered by Headless Chromium" loading="lazy">
      </button>
    </div>`;

  const diffCard = `
    <div class="preview-card">
      <div class="preview-card-head">
        <span>Pixel Diff</span>
        <span style="color:var(--accent-blue);">SSIM ${escHtml(fmtNum(w.comparison.visualSsim, 3))}</span>
      </div>
      <button class="preview-img-btn" type="button" data-zoom-src="${escHtml(diffSrc)}" data-zoom-title="${titleBase} — Pixel Diff">
        <img src="${escHtml(diffSrc)}" alt="${titleBase} pixel difference between lambda-pdf and Chromium" loading="lazy">
      </button>
    </div>`;

  if (mode === "side") return lpCard + crCard;
  if (mode === "diff") return diffCard;
  return lpCard + crCard + diffCard;
}

/* ---------- UI Interactions ---------- */

function setupNav() {
  const toggle = document.getElementById("nav-toggle");
  const nav = document.getElementById("primary-nav");
  if (!toggle || !nav) return;
  toggle.addEventListener("click", () => {
    const open = nav.classList.toggle("open");
    toggle.setAttribute("aria-expanded", String(open));
  });
}

function setupCopyButtons() {
  document.addEventListener("click", async (ev) => {
    const btn = ev.target.closest("[data-copy-target]");
    if (!btn) return;
    const targetId = btn.getAttribute("data-copy-target");
    const targetEl = targetId ? document.getElementById(targetId) : null;
    if (!targetEl) return;
    const text = targetEl.textContent ?? "";
    const original = btn.textContent;
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      const ta = document.createElement("textarea");
      ta.value = text;
      ta.style.position = "fixed";
      ta.style.left = "-9999px";
      document.body.appendChild(ta);
      ta.select();
      document.execCommand("copy");
      ta.remove();
    }
    btn.classList.add("copied");
    btn.textContent = "Copied!";
    setTimeout(() => {
      btn.classList.remove("copied");
      btn.textContent = original;
    }, 1500);
  });
}

function setupInstallTabs() {
  const tabs = document.querySelectorAll("[data-install-pm]");
  const cmdText = document.getElementById("install-cmd-text");
  if (!tabs.length || !cmdText) return;
  for (const tab of tabs) {
    tab.addEventListener("click", () => {
      const pm = tab.getAttribute("data-install-pm");
      if (!pm || !Object.hasOwn(INSTALL_COMMANDS, pm)) return;
      for (const t of tabs) t.setAttribute("aria-selected", String(t === tab));
      cmdText.textContent = INSTALL_COMMANDS[pm];
    });
  }
}

function setupMigrationTabs() {
  const tabs = document.querySelectorAll("[data-mig-tab]");
  const panels = document.querySelectorAll("[data-mig-panel]");
  if (!tabs.length || !panels.length) return;
  for (const tab of tabs) {
    tab.addEventListener("click", () => {
      const key = tab.getAttribute("data-mig-tab");
      for (const t of tabs) t.setAttribute("aria-selected", String(t === tab));
      for (const p of panels) {
        p.hidden = p.getAttribute("data-mig-panel") !== key;
      }
    });
  }
}

function setupLightbox() {
  const lightbox = document.getElementById("lightbox");
  const img = document.getElementById("lightbox-img");
  const title = document.getElementById("lightbox-title");
  const closeBtn = document.getElementById("lightbox-close");
  if (!lightbox || !img || !title || !closeBtn) return;

  const close = () => {
    lightbox.classList.remove("open");
    lightbox.hidden = true;
    img.src = "";
    img.alt = "";
  };

  document.addEventListener("click", (ev) => {
    const zoomBtn = ev.target.closest("[data-zoom-src]");
    if (!zoomBtn) return;
    const src = zoomBtn.getAttribute("data-zoom-src") ?? "";
    const zoomTitle = zoomBtn.getAttribute("data-zoom-title") ?? "Preview";
    img.src = safeUrl(src);
    img.alt = zoomTitle;
    title.textContent = zoomTitle;
    lightbox.hidden = false;
    lightbox.classList.add("open");
    closeBtn.focus();
  });

  closeBtn.addEventListener("click", close);
  lightbox.addEventListener("click", (ev) => {
    if (ev.target === lightbox) close();
  });
  document.addEventListener("keydown", (ev) => {
    if (ev.key === "Escape" && lightbox.classList.contains("open")) close();
  });
}

function showDataError(message) {
  const slot = document.getElementById("data-error-slot");
  if (!slot) return;
  slot.hidden = false;
  slot.innerHTML = `<div class="data-error-banner"><strong>Benchmark data unavailable:</strong> ${escHtml(message)}</div>`;
}

/* ---------- Landing Page Hydration ---------- */

function hydrateHeroKpis(report) {
  const bundleEl = document.getElementById("kpi-bundle");
  if (!bundleEl) return;

  const ps = report.packageSize;
  const bundleRatio = ps.chromiumBinaryDirMb > 0 && ps.lambdaPdfInlineEsmMb > 0
    ? ps.chromiumBinaryDirMb / ps.lambdaPdfInlineEsmMb
    : 0;
  bundleEl.textContent = `${fmtNum(ps.lambdaPdfInlineEsmMb, 2)} MB`;
  document.getElementById("kpi-bundle-sub").textContent =
    `${fmtNum(bundleRatio, 0)}× smaller than ${fmtNum(ps.chromiumBinaryDirMb, 0)} MB Chromium dir`;

  const lpColdCandidates = report.coldStarts.filter((c) => c.engine.startsWith("lambda-pdf") && c.stats.p50Ms > 0);
  const lpFastestCold = lpColdCandidates.sort((a, b) => a.stats.p50Ms - b.stats.p50Ms)[0];
  const crCold = report.coldStarts.find((c) => c.engine === "chromium");
  if (lpFastestCold && crCold && lpFastestCold.stats.p50Ms > 0) {
    const speedup = crCold.stats.p50Ms / lpFastestCold.stats.p50Ms;
    const coldEl = document.getElementById("kpi-cold");
    coldEl.textContent = `${fmtNum(speedup, 2)}×`;
    coldEl.className = "kpi-value" + (speedup >= 1 ? " win" : "");
    document.getElementById("kpi-cold-sub").textContent =
      `${fmtNum(lpFastestCold.stats.p50Ms, 0)} ms (${fmtEngineLabel(lpFastestCold.engine)}) vs ${fmtNum(crCold.stats.p50Ms, 0)} ms Chromium`;
  }

  const lpWarm = report.warmSteadyState.find((w) => w.engine === "lambda-pdf");
  const crWarm = report.warmSteadyState.find((w) => w.engine === "chromium");
  if (lpWarm && crWarm) {
    document.getElementById("kpi-warm").textContent = `${fmtNum(lpWarm.stats.p50Ms, 1)} ms`;
    document.getElementById("kpi-warm-sub").textContent =
      `${fmtNum(lpWarm.pdfsPerSec, 1)} PDFs/s vs ${fmtNum(crWarm.stats.p50Ms, 1)} ms (${fmtNum(crWarm.pdfsPerSec, 1)} PDFs/s)`;
  }

  if (report.costModel.length > 0) {
    const avgSavings = report.costModel.reduce((acc, row) => acc + row.savingsPercentVs1769Mb, 0) /
      report.costModel.length;
    document.getElementById("kpi-savings").textContent = `${fmtNum(avgSavings, 1)}%`;
    document.getElementById("kpi-savings-sub").textContent =
      `Avg across ${report.costModel.length} workloads (256 MB arm64 vs 1769 MB x86_64)`;
  }
}

function setupCostCalculator(report, allWorkloads) {
  const select = document.getElementById("calc-workload");
  const slider = document.getElementById("calc-volume-slider");
  const volLabel = document.getElementById("calc-volume-label");
  const barsEl = document.getElementById("calc-bars");
  const monthlyEl = document.getElementById("calc-monthly-savings");
  const pctEl = document.getElementById("calc-pct-savings");
  const annualEl = document.getElementById("calc-annual-savings");
  const annual2048El = document.getElementById("calc-annual-2048");
  if (!select || !slider || !barsEl) return;

  // Map slider 0..100 logarithmically between 50,000 and 50,000,000 PDFs/mo
  const MIN_VOL = 50_000;
  const MAX_VOL = 50_000_000;
  const sliderToVolume = (val) => {
    const t = Number(val) / 100;
    const raw = MIN_VOL * Math.pow(MAX_VOL / MIN_VOL, t);
    if (raw < 1_000_000) return Math.round(raw / 10_000) * 10_000;
    return Math.round(raw / 100_000) * 100_000;
  };
  const volumeToSlider = (vol) => {
    const clamped = Math.min(MAX_VOL, Math.max(MIN_VOL, vol));
    return Math.round((Math.log(clamped / MIN_VOL) / Math.log(MAX_VOL / MIN_VOL)) * 100);
  };

  select.innerHTML = "";
  const tierGroup = document.createElement("optgroup");
  tierGroup.label = "6 Complexity Tiers";
  for (const w of report.complexityWorkloads) {
    const opt = document.createElement("option");
    opt.value = w.id;
    opt.textContent = w.tier ? `Tier ${w.tier}: ${w.name}` : w.name;
    tierGroup.appendChild(opt);
  }
  const repoGroup = document.createElement("optgroup");
  repoGroup.label = "4 Migrated GitHub Repos";
  for (const r of report.migratedRepos) {
    const opt = document.createElement("option");
    opt.value = r.benchmark.id;
    opt.textContent = `${r.repoName} — ${r.benchmark.name}`;
    repoGroup.appendChild(opt);
  }
  select.appendChild(tierGroup);
  select.appendChild(repoGroup);

  const state = {
    workloadId: allWorkloads[0]?.id ?? "",
    volume: 1_000_000,
    arch: "arm64",
    coldRatio: 0.05,
  };
  slider.value = String(volumeToSlider(state.volume));

  const render = () => {
    const w = allWorkloads.find((item) => item.id === state.workloadId) ?? allWorkloads[0];
    if (!w) return;
    volLabel.textContent = fmtInt(state.volume);

    const lpMs = (1 - state.coldRatio) * w.lambdaPdf.warmP50Ms + state.coldRatio * w.lambdaPdf.coldStartMs;
    const crMs = (1 - state.coldRatio) * w.chromium.warmP50Ms + state.coldRatio * w.chromium.coldStartMs;

    const lp256 = computeLambdaCostUsd(256, lpMs, state.arch, state.volume);
    const lp512 = computeLambdaCostUsd(512, lpMs, state.arch, state.volume);
    const cr1769 = computeLambdaCostUsd(1769, crMs, state.arch, state.volume);
    const cr2048 = computeLambdaCostUsd(2048, crMs, state.arch, state.volume);

    const monthlySaved = cr1769 - lp256;
    const pctSaved = cr1769 > 0 ? (monthlySaved / cr1769) * 100 : 0;
    const annualSaved1769 = monthlySaved * 12;
    const annualSaved2048 = (cr2048 - lp256) * 12;

    monthlyEl.textContent = fmtUsd(monthlySaved);
    pctEl.textContent = `${fmtNum(pctSaved, 1)}% cheaper than 1769 MB Chromium`;
    annualEl.textContent = fmtUsd(annualSaved1769);
    annual2048El.textContent = `${fmtUsd(annualSaved2048)}/yr saved vs 2048 MB Chromium`;

    const maxCost = Math.max(lp256, lp512, cr1769, cr2048, 0.01);
    const rows = [
      { label: `@pdfs/lambda-pdf (256 MB ${state.arch})`, sub: `${fmtNum(lpMs, 0)} ms avg`, cost: lp256, cls: "win" },
      { label: `@pdfs/lambda-pdf (512 MB ${state.arch})`, sub: `${fmtNum(lpMs, 0)} ms avg`, cost: lp512, cls: "neutral" },
      { label: `Headless Chromium (1769 MB ${state.arch})`, sub: `${fmtNum(crMs, 0)} ms avg`, cost: cr1769, cls: "warn" },
      { label: `Headless Chromium (2048 MB ${state.arch})`, sub: `${fmtNum(crMs, 0)} ms avg`, cost: cr2048, cls: "lose" },
    ];
    barsEl.innerHTML = rows.map((r) => {
      const width = Math.max(1.5, (r.cost / maxCost) * 100);
      return `
        <div class="bar-row">
          <div class="bar-row-head">
            <span class="name">${escHtml(r.label)} <span style="color:var(--ink-muted);font-weight:400;">· ${escHtml(r.sub)}</span></span>
            <span class="cost">${escHtml(fmtUsd(r.cost))}/mo</span>
          </div>
          <div class="bar-track"><div class="bar-fill ${r.cls}" style="width:${width.toFixed(1)}%"></div></div>
        </div>`;
    }).join("");
  };

  select.addEventListener("change", () => {
    state.workloadId = select.value;
    render();
  });

  const volPresetBtns = document.querySelectorAll("[data-volume-preset]");
  const syncVolPresets = () => {
    for (const btn of volPresetBtns) {
      btn.classList.toggle("active", Number(btn.getAttribute("data-volume-preset")) === state.volume);
    }
  };
  slider.addEventListener("input", () => {
    state.volume = sliderToVolume(slider.value);
    syncVolPresets();
    render();
  });
  for (const btn of volPresetBtns) {
    btn.addEventListener("click", () => {
      state.volume = Number(btn.getAttribute("data-volume-preset"));
      slider.value = String(volumeToSlider(state.volume));
      syncVolPresets();
      render();
    });
  }

  const archBtns = document.querySelectorAll("[data-arch]");
  for (const btn of archBtns) {
    btn.addEventListener("click", () => {
      state.arch = btn.getAttribute("data-arch");
      for (const b of archBtns) {
        const active = b === btn;
        b.classList.toggle("active", active);
        b.setAttribute("aria-pressed", String(active));
      }
      render();
    });
  }

  const ratioBtns = document.querySelectorAll("[data-cold-ratio]");
  for (const btn of ratioBtns) {
    btn.addEventListener("click", () => {
      state.coldRatio = Number(btn.getAttribute("data-cold-ratio"));
      for (const b of ratioBtns) {
        const active = b === btn;
        b.classList.toggle("active", active);
        b.setAttribute("aria-pressed", String(active));
      }
      render();
    });
  }

  render();
}

function setupComparator(allWorkloads, opts) {
  const { selectId, pillsId, badgesId, descId, gridId, modeBtnSelector } = opts;
  const select = selectId ? document.getElementById(selectId) : null;
  const pills = pillsId ? document.getElementById(pillsId) : null;
  const badges = badgesId ? document.getElementById(badgesId) : null;
  const desc = descId ? document.getElementById(descId) : null;
  const grid = gridId ? document.getElementById(gridId) : null;
  if (!grid || !allWorkloads.length) return;

  let activeId = allWorkloads[0].id;
  let viewMode = "all";

  if (select) {
    select.innerHTML = allWorkloads
      .map((w) => {
        const prefix = w.tier ? `Tier ${w.tier}: ` : "Repo: ";
        return `<option value="${escHtml(w.id)}">${escHtml(prefix + w.name)}</option>`;
      })
      .join("");
    select.addEventListener("change", () => {
      activeId = select.value;
      render();
    });
  }

  if (pills) {
    pills.innerHTML = allWorkloads
      .map((w) => {
        const label = w.tier ? `T${w.tier} · ${w.name}` : w.name;
        return `<button class="pill-btn" type="button" data-workload-pill="${escHtml(w.id)}">${escHtml(label)}</button>`;
      })
      .join("");
    pills.addEventListener("click", (ev) => {
      const btn = ev.target.closest("[data-workload-pill]");
      if (!btn) return;
      activeId = btn.getAttribute("data-workload-pill");
      if (select) select.value = activeId;
      render();
    });
  }

  if (modeBtnSelector) {
    const modeBtns = document.querySelectorAll(modeBtnSelector);
    for (const btn of modeBtns) {
      btn.addEventListener("click", () => {
        viewMode = btn.getAttribute("data-preview-mode") ?? "all";
        for (const b of modeBtns) {
          const active = b === btn;
          b.classList.toggle("active", active);
          b.setAttribute("aria-pressed", String(active));
        }
        render();
      });
    }
  }

  const render = () => {
    const w = allWorkloads.find((item) => item.id === activeId) ?? allWorkloads[0];
    if (pills) {
      for (const btn of pills.querySelectorAll("[data-workload-pill]")) {
        const isActive = btn.getAttribute("data-workload-pill") === w.id;
        btn.classList.toggle("active", isActive);
        btn.setAttribute("aria-pressed", String(isActive));
      }
    }
    if (badges) badges.innerHTML = buildMetricBadges(w);
    if (desc) desc.textContent = w.description;
    grid.className = "preview-grid" + (viewMode === "side" ? " view-side" : viewMode === "diff" ? " view-diff" : "");
    grid.innerHTML = buildPreviewCards(w, viewMode);
  };

  render();
}

/* ---------- Benchmarks Page Hydration ---------- */

function renderEnvBanner(report) {
  const el = document.getElementById("bench-env-banner");
  if (!el) return;
  const env = report.environment;
  const items = [
    ["Generated", new Date(report.generatedAt).toISOString().replace("T", " ").slice(0, 19) + " UTC"],
    ["OS / Arch", `${env.os} (${env.arch})`],
    ["CPU", `${env.cpuModel} (${env.cpuCores} cores)`],
    ["Deno / Node", `${env.denoVersion} / ${env.nodeVersion}`],
    ["Chromium", env.chromiumVersion],
    ["Memory Accounting", env.resourceMode],
  ];
  el.innerHTML = items
    .map(([k, v]) => `<div class="env-item"><div class="k">${escHtml(k)}</div><div class="v">${escHtml(v)}</div></div>`)
    .join("");
}

function renderPackageSizeChart(report) {
  const el = document.getElementById("chart-package-size");
  const statsEl = document.getElementById("package-size-stats");
  if (!el) return;

  const ps = report.packageSize;
  const bars = [
    { label: "@pdfs/lambda-pdf inline ESM", value: ps.lambdaPdfInlineEsmMb, color: "#10b981" },
    { label: "AWS Lambda zip limit", value: ps.awsLambdaZipLimitMb, color: "#3b82f6" },
    { label: "@sparticuz/chromium zip (ref)", value: ps.sparticuzZipReferenceMb, color: "#f59e0b" },
    { label: "AWS Lambda unzipped limit", value: ps.awsLambdaUnzippedLimitMb, color: "#64748b" },
    { label: "Chromium binary dir (measured)", value: ps.chromiumBinaryDirMb, color: "#f43f5e" },
    { label: "@sparticuz/chromium unpacked (ref)", value: ps.sparticuzUnpackedReferenceMb, color: "#e11d48" },
  ];
  const maxVal = Math.max(...bars.map((b) => b.value), 1) * 1.12;
  const labelW = 240;
  const plotW = 540;
  const rowH = 42;
  const topPad = 18;
  const height = topPad + bars.length * rowH + 18;

  const rowsSvg = bars
    .map((b, i) => {
      const y = topPad + i * rowH;
      const bw = Math.max(4, (b.value / maxVal) * plotW);
      return `
        <text x="${labelW - 12}" y="${y + 20}" text-anchor="end" fill="#0f172a" font-size="13" font-weight="600" font-family="ui-sans-serif, system-ui, sans-serif">${escHtml(b.label)}</text>
        <rect x="${labelW}" y="${y + 6}" width="${plotW}" height="22" rx="6" fill="#f1f5f9"/>
        <rect x="${labelW}" y="${y + 6}" width="${bw.toFixed(1)}" height="22" rx="6" fill="${b.color}"/>
        <text x="${(labelW + bw + 8).toFixed(1)}" y="${y + 21}" fill="#0f172a" font-size="12.5" font-weight="700" font-family="ui-monospace, monospace">${escHtml(fmtNum(b.value, 2))} MB</text>`;
    })
    .join("");

  el.innerHTML = `<svg viewBox="0 0 880 ${height}" role="img" aria-label="Package size comparison bar chart">
    <title>Package Footprint Comparison in MB</title>
    ${rowsSvg}
  </svg>`;

  if (statsEl) {
    statsEl.innerHTML = [
      ["Raw Wasm", `${fmtNum(ps.lambdaPdfRawWasmMb, 2)} MB`, ""],
      ["Gzip Wasm", `${fmtNum(ps.lambdaPdfGzipWasmMb, 2)} MB`, "win"],
      ["Inline ESM", `${fmtNum(ps.lambdaPdfInlineEsmMb, 2)} MB`, "win"],
      ["JSR Total", `${fmtNum(ps.lambdaPdfJsrTotalMb, 2)} MB`, ""],
    ].map(([k, v, cls]) => `<div class="mini-stat"><div class="k">${escHtml(k)}</div><div class="v ${cls}">${escHtml(v)}</div></div>`).join("");
  }
}

function renderColdStarts(report) {
  const chartEl = document.getElementById("chart-cold-starts");
  const tbody = document.getElementById("cold-starts-tbody");
  if (!chartEl || !tbody) return;

  const list = report.coldStarts;
  const totals = list.map((c) => c.avgSpawnMs + c.avgInitMs + c.avgFirstRenderMs);
  const maxTotal = Math.max(...totals, 1) * 1.15;
  const labelW = 190;
  const plotW = 570;
  const rowH = 54;
  const topPad = 36;
  const height = topPad + list.length * rowH + 14;

  const barsSvg = list
    .map((c, i) => {
      const y = topPad + i * rowH;
      const wSpawn = (c.avgSpawnMs / maxTotal) * plotW;
      const wInit = (c.avgInitMs / maxTotal) * plotW;
      const wFirst = (c.avgFirstRenderMs / maxTotal) * plotW;
      const total = c.avgSpawnMs + c.avgInitMs + c.avgFirstRenderMs;
      return `
        <text x="${labelW - 12}" y="${y + 24}" text-anchor="end" fill="#0f172a" font-size="13" font-weight="700" font-family="ui-sans-serif, system-ui, sans-serif">${escHtml(fmtEngineLabel(c.engine))}</text>
        <rect x="${labelW}" y="${y + 8}" width="${plotW}" height="24" rx="6" fill="#f1f5f9"/>
        <rect x="${labelW}" y="${y + 8}" width="${wSpawn.toFixed(1)}" height="24" fill="#38bdf8"/>
        <rect x="${(labelW + wSpawn).toFixed(1)}" y="${y + 8}" width="${wInit.toFixed(1)}" height="24" fill="#2563eb"/>
        <rect x="${(labelW + wSpawn + wInit).toFixed(1)}" y="${y + 8}" width="${wFirst.toFixed(1)}" height="24" fill="#10b981"/>
        <text x="${(labelW + wSpawn + wInit + wFirst + 8).toFixed(1)}" y="${y + 24}" fill="#0f172a" font-size="12.5" font-weight="700" font-family="ui-monospace, monospace">${escHtml(fmtNum(total, 0))} ms</text>`;
    })
    .join("");

  chartEl.innerHTML = `<svg viewBox="0 0 880 ${height}" role="img" aria-label="Cold start breakdown stacked bar chart">
    <title>Cold-Start Breakdown: Spawn, Init, First Render</title>
    <g transform="translate(${labelW}, 14)" font-size="12" font-family="ui-sans-serif, system-ui, sans-serif" font-weight="600" fill="#334155">
      <rect x="0" y="-9" width="12" height="12" rx="2" fill="#38bdf8"/><text x="17" y="1">Spawn</text>
      <rect x="85" y="-9" width="12" height="12" rx="2" fill="#2563eb"/><text x="102" y="1">Init / Launch</text>
      <rect x="205" y="-9" width="12" height="12" rx="2" fill="#10b981"/><text x="222" y="1">First Render</text>
    </g>
    ${barsSvg}
  </svg>`;

  tbody.innerHTML = list
    .map((c) => `
      <tr>
        <td><strong>${escHtml(fmtEngineLabel(c.engine))}</strong></td>
        <td class="num">${escHtml(c.stats.samples)}</td>
        <td class="num">${escHtml(fmtNum(c.avgSpawnMs, 1))}</td>
        <td class="num">${escHtml(fmtNum(c.avgInitMs, 1))}</td>
        <td class="num">${escHtml(fmtNum(c.avgFirstRenderMs, 1))}</td>
        <td class="num"><strong>${escHtml(fmtNum(c.stats.p50Ms, 1))}</strong></td>
        <td class="num">${escHtml(fmtNum(c.stats.p95Ms, 1))}</td>
        <td class="num">${escHtml(fmtNum(c.peakPssMb, 1))}</td>
      </tr>`)
    .join("");
}

function renderLambdaTiers(report) {
  const tbody = document.getElementById("lambda-tiers-tbody");
  if (!tbody) return;
  tbody.innerHTML = report.lambdaTiers
    .map((t) => {
      const lpBadge = t.lambdaPdf.survived
        ? `<span class="status-pill status-pass">PASS</span>`
        : `<span class="status-pill status-oom" title="${escHtml(t.lambdaPdf.failureReason ?? "OOM")}">OOM</span>`;
      const crBadge = t.chromium.survived
        ? `<span class="status-pill status-pass">PASS</span>`
        : `<span class="status-pill status-oom" title="${escHtml(t.chromium.failureReason ?? "OOM")}">OOM</span>`;
      return `
        <tr>
          <td><strong>${escHtml(t.memoryMb)} MB</strong></td>
          <td class="num">${escHtml(fmtNum(t.vcpuEquivalent, 2))}</td>
          <td>${lpBadge}${t.lambdaPdf.failureReason ? ` <small style="color:var(--lose-ink);">${escHtml(t.lambdaPdf.failureReason)}</small>` : ""}</td>
          <td class="num">${escHtml(fmtNum(t.lambdaPdf.peakPssMb, 1))} MB</td>
          <td class="num">${t.lambdaPdf.survived ? escHtml(fmtNum(t.lambdaPdf.totalMs, 1) + " ms") : "—"}</td>
          <td>${crBadge}${t.chromium.failureReason ? ` <small style="color:var(--lose-ink);">${escHtml(t.chromium.failureReason)}</small>` : ""}</td>
          <td class="num">${escHtml(fmtNum(t.chromium.peakPssMb, 1))} MB</td>
          <td class="num">${t.chromium.survived ? escHtml(fmtNum(t.chromium.totalMs, 1) + " ms") : "—"}</td>
        </tr>`;
    })
    .join("");
}

function renderWarmSteadyState(report) {
  const latEl = document.getElementById("chart-warm-latency");
  const memEl = document.getElementById("chart-warm-memory");
  const tbody = document.getElementById("warm-tbody");
  if (!latEl || !memEl || !tbody) return;

  const list = report.warmSteadyState;
  const maxLat = Math.max(...list.map((w) => w.stats.p99Ms), 1) * 1.18;
  const metrics = ["p50Ms", "p95Ms", "p99Ms"];
  const labels = ["p50", "p95", "p99"];

  const latBars = list
    .map((w, gi) => {
      const yBase = 40 + gi * 92;
      const color = w.engine === "lambda-pdf" ? "#10b981" : "#f43f5e";
      const rows = metrics
        .map((m, mi) => {
          const val = w.stats[m];
          const y = yBase + mi * 22;
          const bw = Math.max(4, (val / maxLat) * 320);
          return `
            <text x="58" y="${y + 13}" text-anchor="end" fill="#475569" font-size="11.5" font-family="ui-monospace, monospace">${labels[mi]}</text>
            <rect x="66" y="${y}" width="320" height="16" rx="4" fill="#f1f5f9"/>
            <rect x="66" y="${y}" width="${bw.toFixed(1)}" height="16" rx="4" fill="${color}"/>
            <text x="${(66 + bw + 6).toFixed(1)}" y="${y + 12.5}" fill="#0f172a" font-size="11.5" font-weight="700" font-family="ui-monospace, monospace">${escHtml(fmtNum(val, 1))} ms</text>`;
        })
        .join("");
      return `<text x="12" y="${yBase - 8}" fill="#0f172a" font-size="13" font-weight="700" font-family="ui-sans-serif, system-ui, sans-serif">${escHtml(fmtEngineLabel(w.engine))}</text>${rows}`;
    })
    .join("");

  latEl.innerHTML = `<svg viewBox="0 0 470 ${40 + list.length * 92}" role="img" aria-label="Warm steady-state latency percentiles">
    <title>Warm Latency p50, p95, p99</title>
    ${latBars}
  </svg>`;

  // Memory line chart
  const allPts = list.flatMap((w) => w.memorySeriesMb ?? []);
  if (allPts.length > 0) {
    const maxIter = Math.max(...allPts.map((p) => p.iter), 1);
    const maxRss = Math.max(...allPts.map((p) => p.rssMb), 1) * 1.15;
    const minRss = 0;
    const padL = 54, padR = 16, padT = 28, padB = 34;
    const W = 470, H = 224;
    const pW = W - padL - padR, pH = H - padT - padB;
    const xOf = (iter) => padL + (iter / maxIter) * pW;
    const yOf = (mb) => padT + pH - ((mb - minRss) / (maxRss - minRss)) * pH;

    const gridLines = [0, 0.25, 0.5, 0.75, 1]
      .map((t) => {
        const y = padT + pH * (1 - t);
        const val = minRss + (maxRss - minRss) * t;
        return `<line x1="${padL}" y1="${y.toFixed(1)}" x2="${W - padR}" y2="${y.toFixed(1)}" stroke="#e2e8f0" stroke-width="1"/>
          <text x="${padL - 8}" y="${(y + 4).toFixed(1)}" text-anchor="end" fill="#64748b" font-size="10.5" font-family="ui-monospace, monospace">${escHtml(fmtNum(val, 0))}</text>`;
      })
      .join("");

    const seriesSvg = list
      .map((w) => {
        const pts = (w.memorySeriesMb ?? [])
          .map((p) => `${xOf(p.iter).toFixed(1)},${yOf(p.rssMb).toFixed(1)}`)
          .join(" ");
        const color = w.engine === "lambda-pdf" ? "#10b981" : "#f43f5e";
        return pts ? `<polyline fill="none" stroke="${color}" stroke-width="2.5" points="${pts}"/>` : "";
      })
      .join("");

    memEl.innerHTML = `<svg viewBox="0 0 ${W} ${H}" role="img" aria-label="RSS memory over warm iterations">
      <title>RSS Memory (MB) Across Warm Iterations</title>
      <g font-size="11.5" font-weight="600" font-family="ui-sans-serif, system-ui, sans-serif" fill="#334155">
        <line x1="${padL}" y1="12" x2="${padL + 16}" y2="12" stroke="#10b981" stroke-width="3"/><text x="${padL + 22}" y="16">lambda-pdf</text>
        <line x1="${padL + 110}" y1="12" x2="${padL + 126}" y2="12" stroke="#f43f5e" stroke-width="3"/><text x="${padL + 132}" y="16">Chromium</text>
      </g>
      ${gridLines}
      ${seriesSvg}
      <text x="${padL + pW / 2}" y="${H - 8}" text-anchor="middle" fill="#64748b" font-size="11" font-family="ui-sans-serif, system-ui, sans-serif">Iteration (0 → ${escHtml(maxIter)})</text>
      <text x="14" y="${padT + pH / 2}" text-anchor="middle" transform="rotate(-90 14 ${padT + pH / 2})" fill="#64748b" font-size="10.5" font-family="ui-sans-serif, system-ui, sans-serif">RSS (MB)</text>
    </svg>`;
  } else {
    memEl.innerHTML = `<p style="color:var(--ink-muted);margin:0;">No memory series samples recorded.</p>`;
  }

  tbody.innerHTML = list
    .map((w) => `
      <tr>
        <td><strong>${escHtml(fmtEngineLabel(w.engine))}</strong></td>
        <td class="num">${escHtml(w.iterations)}</td>
        <td class="num"><strong>${escHtml(fmtNum(w.stats.p50Ms, 2))}</strong></td>
        <td class="num">${escHtml(fmtNum(w.stats.p95Ms, 2))}</td>
        <td class="num">${escHtml(fmtNum(w.stats.p99Ms, 2))}</td>
        <td class="num">${escHtml(fmtNum(w.pdfsPerSec, 1))}</td>
        <td class="num">${escHtml(fmtNum(w.pagesPerSec, 1))}</td>
        <td class="num">${escHtml(fmtNum(w.peakPssMb, 1))}</td>
        <td class="num">${escHtml(fmtNum(w.rssSlopeKbPerIter, 2))}</td>
      </tr>`)
    .join("");
}

function renderComplexityTable(report) {
  const tbody = document.getElementById("complexity-tbody");
  if (!tbody) return;
  tbody.innerHTML = report.complexityWorkloads
    .map((w) => `
      <tr>
        <td><strong>Tier ${escHtml(w.tier ?? "?")}: ${escHtml(w.name)}</strong><br><small style="color:var(--ink-muted);">${escHtml(w.category)}</small></td>
        <td class="num">${escHtml(w.lambdaPdf.pdf.pages)} / ${escHtml(w.chromium.pdf.pages)}</td>
        <td class="num">${escHtml(fmtNum(w.lambdaPdf.coldStartMs, 0))} vs ${escHtml(fmtNum(w.chromium.coldStartMs, 0))}</td>
        <td class="num">${escHtml(fmtNum(w.lambdaPdf.warmP50Ms, 1))} vs ${escHtml(fmtNum(w.chromium.warmP50Ms, 1))}</td>
        <td class="num"><span class="status-pill ${w.speedupWarm >= 1 ? "status-pass" : "status-oom"}">${escHtml(fmtNum(w.speedupWarm, 2))}×</span></td>
        <td class="num">${escHtml(fmtNum(w.lambdaPdf.peakPssMb, 0))} vs ${escHtml(fmtNum(w.chromium.peakPssMb, 0))}</td>
        <td class="num">${escHtml(fmtNum(w.lambdaPdf.pdf.sizeKb, 1))} vs ${escHtml(fmtNum(w.chromium.pdf.sizeKb, 1))}</td>
        <td class="num">${escHtml(fmtPct(w.comparison.textJaccard))}</td>
        <td class="num">${escHtml(fmtNum(w.comparison.visualSsim, 3))}</td>
      </tr>`)
    .join("");

  setupComparator(report.complexityWorkloads, {
    pillsId: "tier-preview-pills",
    badgesId: "tier-preview-badges",
    gridId: "tier-preview-grid",
  });
}

function renderMigratedRepos(report) {
  const container = document.getElementById("migrated-repos-container");
  if (!container) return;

  container.innerHTML = report.migratedRepos
    .map((r, idx) => {
      const b = r.benchmark;
      const bundleDropPct = r.originalBundleMb > 0
        ? (1 - r.migratedBundleMb / r.originalBundleMb) * 100
        : 0;
      const diffId = `repo-diff-${idx}`;
      return `
        <article class="repo-card">
          <div class="repo-card-header">
            <div>
              <h3 class="repo-card-title">
                <a href="${escHtml(safeUrl(r.repoUrl))}" target="_blank" rel="noopener noreferrer">${escHtml(r.repoName)} ↗</a>
              </h3>
              <div class="repo-card-domain">${escHtml(r.domain)} — ${escHtml(b.name)}</div>
            </div>
            <div class="repo-meta-badges">
              <span class="metric-badge info">★ ${escHtml(fmtInt(r.stars))}</span>
              <span class="metric-badge">${escHtml(r.license)}</span>
              <span class="metric-badge win">${escHtml(r.linesChanged)} lines changed</span>
            </div>
          </div>

          <p style="margin:0 0 1rem;color:var(--ink-secondary);font-size:0.95rem;">${escHtml(r.migrationNotes)}</p>

          <div class="repo-deps-grid">
            <div class="deps-box removed">
              <strong>Removed Dependencies</strong>
              ${r.originalDeps.map((d) => `<code>${escHtml(d)}</code>`).join(" ")}
            </div>
            <div class="deps-box added">
              <strong>Migrated Dependencies</strong>
              ${r.migratedDeps.map((d) => `<code>${escHtml(d)}</code>`).join(" ")}
            </div>
          </div>

          <div class="repo-stats-row">
            <div class="mini-stat"><div class="k">Bundle Size</div><div class="v win">${escHtml(fmtNum(r.migratedBundleMb, 2))} MB <small style="font-weight:500;">(−${escHtml(fmtNum(bundleDropPct, 1))}%)</small></div></div>
            <div class="mini-stat"><div class="k">Cold Speedup</div><div class="v ${b.speedupCold >= 1 ? "win" : ""}">${escHtml(fmtNum(b.speedupCold, 2))}×</div></div>
            <div class="mini-stat"><div class="k">Warm Speedup</div><div class="v ${b.speedupWarm >= 1 ? "win" : ""}">${escHtml(fmtNum(b.speedupWarm, 2))}×</div></div>
            <div class="mini-stat"><div class="k">Peak Memory</div><div class="v ${b.memoryReductionRatio >= 1 ? "win" : ""}">${escHtml(fmtNum(b.memoryReductionRatio, 2))}× ${b.memoryReductionRatio >= 1 ? "lower" : "ratio"}</div></div>
            <div class="mini-stat"><div class="k">Text Jaccard</div><div class="v">${escHtml(fmtPct(b.comparison.textJaccard))}</div></div>
            <div class="mini-stat"><div class="k">Visual SSIM</div><div class="v">${escHtml(fmtNum(b.comparison.visualSsim, 3))}</div></div>
          </div>

          <div class="code-card" style="margin-bottom:1.25rem;">
            <div class="code-card-header">
              <span>${escHtml(r.repoName)} — migration diff (${escHtml(fmtNum(r.originalBundleMb, 1))} MB → ${escHtml(fmtNum(r.migratedBundleMb, 2))} MB)</span>
              <button class="copy-btn" type="button" data-copy-target="${diffId}">Copy diff</button>
            </div>
            <pre><code id="${diffId}">${renderDiffHtml(r.diffSnippet)}</code></pre>
          </div>

          <div class="preview-grid">${buildPreviewCards(b, "all")}</div>
        </article>`;
    })
    .join("");
}

/* ---------- Boot ---------- */

async function init() {
  setupNav();
  setupCopyButtons();
  setupInstallTabs();
  setupMigrationTabs();
  setupLightbox();

  const needsData = Boolean(
    document.getElementById("hero-kpi-grid") ||
      document.getElementById("calc-workload") ||
      document.getElementById("comparator-grid") ||
      document.getElementById("bench-env-banner"),
  );
  if (!needsData) return;

  let report;
  try {
    const res = await fetch("./data/results.json", { cache: "no-cache" });
    if (!res.ok) throw new Error(`HTTP ${res.status} fetching ./data/results.json`);
    report = await res.json();
  } catch (err) {
    showDataError(
      `Could not load ./data/results.json (${err instanceof Error ? err.message : String(err)}). Serve docs/ over HTTP (e.g. npx serve docs) to view live benchmarks.`,
    );
    return;
  }

  const allWorkloads = [
    ...report.complexityWorkloads,
    ...report.migratedRepos.map((r) => r.benchmark),
  ];

  hydrateHeroKpis(report);
  setupCostCalculator(report, allWorkloads);
  setupComparator(allWorkloads, {
    selectId: "comparator-select",
    pillsId: "comparator-pills",
    badgesId: "comparator-badges",
    descId: "comparator-desc",
    gridId: "comparator-grid",
    modeBtnSelector: "[data-preview-mode]",
  });

  renderEnvBanner(report);
  renderPackageSizeChart(report);
  renderColdStarts(report);
  renderLambdaTiers(report);
  renderWarmSteadyState(report);
  renderComplexityTable(report);
  renderMigratedRepos(report);
}

init();
