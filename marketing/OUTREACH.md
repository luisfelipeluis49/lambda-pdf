# `@pdfs/lambda-pdf` (`v0.8.7`) — Developer Outreach Directory & 7-Day Launch Calendar

> **Canonical Links:**
> - Site: `https://luis-silva.me/lambda-pdf/` · Live Playground: `https://luis-silva.me/lambda-pdf/playground.html`
> - Benchmarks & Raw JSON: `https://luis-silva.me/lambda-pdf/benchmarks.html`
> - GitHub Repo (MIT): `https://github.com/luisfelipeluis49/lambda-pdf`
> - JSR: `https://jsr.io/@pdfs/lambda-pdf` · npm: `https://www.npmjs.com/package/@pdfs/lambda-pdf`

---

## 1. Developer Newsletters

Send concise, technical, hype-free pitches directly to editors/submission forms. Always link the interactive playground/benchmarks page alongside the GitHub repo.

| Newsletter | Submission URL / Contact | Best Day & Time to Submit |
|---|---|---|
| **Node Weekly** | `https://nodeweekly.com/submit` · `node@cooperpress.com` | Mon–Tue before 14:00 UTC (publishes Thu) |
| **JavaScript Weekly** | `https://javascriptweekly.com/submit` · `js@cooperpress.com` | Tue–Wed before 14:00 UTC (publishes Fri) |
| **This Week in Rust** | PR to `https://github.com/rust-lang/this-week-in-rust` (`draft/` folder) | Mon–Tue before 18:00 UTC (publishes Wed) |
| **Deno News / Deno Blog** | `https://deno.com/blog` · `news@deno.com` / Deno Discord `#showcase` | Mon–Wed |
| **Bytes.dev** | `https://bytes.dev` · `tyler@ui.dev` / `@uidotdev` | Tue–Wed (publishes Mon & Thu) |
| **TLDR / TLDR Web Dev** | `https://tldr.tech/submit` · `dan@tldrnewsletter.com` | Sun–Tue before 15:00 UTC (daily) |
| **Serverless Status** | `https://serverless.email/` · `serverless@cooperpress.com` | Mon–Tue (publishes Fri) |
| **Console.dev** | `https://console.dev/submit/` · `hello@console.dev` | Mon–Tue (publishes Thu; prefers beta/new OSS tools) |
| **Pointer.io** | `https://www.pointer.io/` · `tips@pointer.io` | Mon–Wed (deep engineering posts — send the Dev.to deep dive!) |
| **Changelog News** | `https://changelog.com/news/submit` · `editors@changelog.com` | Thu–Fri (records Fri, publishes Mon) |
| **Web Tools Weekly** | `https://webtoolsweekly.com/` · `louis@webtoolsweekly.com` | Mon–Tue (publishes Thu) |

### Tailored 3-Sentence Pitches

#### Node Weekly
> We just released `@pdfs/lambda-pdf` v0.8.7 (MIT), a drop-in Puppeteer `page.pdf()` replacement compiled from Rust + Google Skia to WebAssembly (`3.72 MB` vs `280 MB` Chromium, compatible with Node.js 18+). In reproducible benchmarks against `puppeteer-core@24.43.1` (Chrome 159), it renders styled invoices `4.72×` faster (`20.4 ms` vs `96.1 ms` warm p50) and survives 128 MB AWS Lambda at `92.1 MB` peak PSS where Chromium OOMs. Live browser Wasm playground, side-by-side Chromium visual diffs, and source: `https://luis-silva.me/lambda-pdf/` · `https://github.com/luisfelipeluis49/lambda-pdf`.

#### JavaScript Weekly
> `@pdfs/lambda-pdf` v0.8.7 is a Puppeteer-compatible HTML/CSS-to-PDF engine powered by Rust, Google Skia, and Taffy compiled to WebAssembly — running in Node.js 18+, Deno, Bun, AWS Lambda, and Cloudflare Workers (`2.44 MiB` gzipped `wasm-lite`, zero `nodejs_compat`) with zero headless Chromium. It supports all 18 Puppeteer `PDFOptions`, Tailwind CSS v3/v4 (`@layer`, `oklch()`, CSS nesting), native vector `<svg>`, HarfBuzz/BiDi RTL text, and PDF/A-3b ZUGFeRD/Factur-X attachments, while rendering `4.7×` faster than Puppeteer. Try it live in the browser (client-side Wasm) or view the Chrome visual diff benchmarks at `https://luis-silva.me/lambda-pdf/`.

#### This Week in Rust
> *(Submit as a PR under "Crate of the Week" / "Project Updates" & "Observations/Thoughts" with the Dev.to deep-dive link!)*
>
> **Article pitch:** *How We Fit Google Skia, HarfBuzz, WOFF2, and PDF/A-3b into 2.44 MiB for Cloudflare Workers Free Plan* — a technical walkthrough of compiling `skia-safe` (0.91.0), `taffy` (0.9.2), `rustybuzz`, `unicode-bidi`, and a custom pure-Rust PDF post-processor (`pdf_post.rs`) to `wasm32-unknown-emscripten`. Covers stripping `-fwasm-exceptions` injected by `rustc 1.93+` for `emsdk 4.0.10`, capping Binaryen inlining (`--one-caller-inline-max-function-size=1200`) with a 120 KB max-function CI gate, and why Skia's `"textlayout"` feature is required for HarfBuzz PDF font subsetting. Repo: `https://github.com/luisfelipeluis49/lambda-pdf`.

#### Deno News / Deno Blog
> `@pdfs/lambda-pdf` (`jsr:@pdfs/lambda-pdf`, v0.8.7, MIT) is a pure Rust + Google Skia WebAssembly HTML-to-PDF engine published first-class on JSR with strict zero-slow-types exports and a dedicated `./workers` entrypoint. It gives Deno, Node, Bun, AWS Lambda (128 MB), and Cloudflare Workers drop-in Puppeteer `page.pdf()` parity — `4.7×` faster than headless Chrome, with built-in Tailwind v3/v4, vector SVG, HarfBuzz RTL, PDF/A-3b, and SSRF protection. Live playground and reproducible Deno benchmark suite: `https://luis-silva.me/lambda-pdf/` · `https://jsr.io/@pdfs/lambda-pdf`.

#### Bytes.dev
> Someone compiled Google Skia, HarfBuzz, Taffy Flexbox/Grid, and a Tailwind v4 CSS engine into a `2.44 MiB` Wasm binary so you never have to deploy a `280 MB` headless Chromium layer to AWS Lambda or Cloudflare Workers again. `@pdfs/lambda-pdf` is a drop-in Puppeteer `page.pdf()` replacement that runs in `20 ms` warm (`4.7×` faster than Chrome), survives 128 MB Lambda (`92.1 MB` PSS), and even runs 100% client-side in an interactive browser playground. Honest caveat: no client-side JS execution — pre-render your React/Vue HTML first: `https://luis-silva.me/lambda-pdf/`.

#### TLDR / TLDR Web Dev
> `@pdfs/lambda-pdf` (MIT, `v0.8.7`) is a drop-in Puppeteer HTML-to-PDF engine built with Rust + Google Skia compiled to WebAssembly (`3.72 MB` ESM, or `2.44 MiB` gzipped for Cloudflare Workers with zero `nodejs_compat`). It runs on 128 MB AWS Lambda (`92.1 MB` peak PSS, `$0.28/1M` PDFs vs `$3.10` Puppeteer) and renders `4.7×` faster than Chrome while supporting Tailwind v3/v4, vector SVG, and EU PDF/A-3b ZUGFeRD/Factur-X e-invoices. Live Wasm playground + honest side-by-side Chrome visual diffs: `https://luis-silva.me/lambda-pdf/`.

#### Serverless Status
> With AWS Lambda billing the `INIT` phase since August 2025, unpacking `@sparticuz/chromium` into `/tmp` adds ~1.4s of billed cold-start overhead on 2048 MB functions. `@pdfs/lambda-pdf` (MIT) replaces headless Chromium with a `3.72 MB` Rust + Skia WebAssembly bundle that survives 128 MB `arm64` Lambda at `92.1 MB` PSS (`$0.28` vs `$4.49` per 1M PDFs) and also ships a `2.44 MiB` `wasm-lite` entrypoint for Cloudflare Workers with zero `nodejs_compat`. Reproducible SAM/Workers benchmark harnesses and live playground: `https://luis-silva.me/lambda-pdf/benchmarks.html`.

#### Console.dev
> `@pdfs/lambda-pdf` is an MIT-licensed Rust + Google Skia HTML/CSS-to-PDF engine compiled to WebAssembly for serverless runtimes (AWS Lambda 128 MB, Cloudflare Workers Free/Paid, GCP Cloud Functions, Azure Functions, Deno, Node, Bun). Unlike browser wrappers, it embeds HarfBuzz-subsetted Brotli-11 fonts, Taffy Flexbox/Grid, Tailwind v3/v4 CSS support, and a pure-Rust PDF post-processor for PDF/A-3b ZUGFeRD/Factur-X, PDF/UA-1, and AES-256 R=6 encryption in a `2.44–2.79 MiB` gzipped Wasm artifact. Includes an interactive in-browser Wasm playground and side-by-side Chromium visual diffs: `https://luis-silva.me/lambda-pdf/`.

#### Pointer.io
> *(Best angle: send the technical deep-dive article once published on Dev.to/Hashnode!)*
> We documented the systems engineering behind shrinking Google Skia (`skia-safe`), Taffy, HarfBuzz (`rustybuzz`), WOFF2, and a pure-Rust PDF/A-3b post-processor into a `2.44 MiB` gzipped Wasm binary that runs on Cloudflare Workers and survives 128 MB AWS Lambda (`92.1 MB` peak PSS). The post covers V8 TurboFan Wasm compilation memory spikes, Binaryen's single-caller inlining traps, `emsdk 4.0.10` vs `rustc 1.93+` `-fwasm-exceptions`, and transparent SSIM visual diffs against Chrome 159. Article: `[DEV_TO_ARTICLE_URL]` · Repo: `https://github.com/luisfelipeluis49/lambda-pdf`.

#### Changelog News
> `@pdfs/lambda-pdf` v0.8.7 (MIT) compiles Rust, Google Skia, Taffy, and `rustybuzz` into a `2.44 MiB` gzipped Wasm drop-in replacement for Puppeteer's `page.pdf()`, eliminating `280 MB` headless Chromium binaries on AWS Lambda (runs at `92.1 MB` PSS on 128 MB tier) and Cloudflare Workers (zero `nodejs_compat`). It includes Tailwind v3/v4 CSS, native vector SVG, EU Factur-X/ZUGFeRD PDF/A-3b support, SSRF protection, and a bundled AI migration skill (`SKILL.md`) to swap Puppeteer out safely. Interactive browser playground & full benchmarks: `https://luis-silva.me/lambda-pdf/`.

#### Web Tools Weekly
> `@pdfs/lambda-pdf` is a lightweight, Puppeteer-compatible HTML/CSS-to-PDF engine powered by Rust and Google Skia in WebAssembly — no headless browser or system fonts required. It supports Tailwind CSS v3/v4 (`@layer`, `oklch()`, CSS nesting), Flexbox/Grid, inline vector SVG, custom WOFF2/variable fonts, and all 18 Puppeteer `PDFOptions`, plus a live browser-based Wasm playground to test HTML-to-PDF rendering instantly. Site & playground: `https://luis-silva.me/lambda-pdf/` · GitHub: `https://github.com/luisfelipeluis49/lambda-pdf`.

---

## 2. Curated Awesome Lists & Directories

Check each repo's `CONTRIBUTING.md` before opening a PR (alphabetical ordering, punctuation, no promotional adjectives).

### 2.1 GitHub Awesome Lists

| Repo | Target Section | Copy-Paste Markdown Line |
|---|---|---|
| `https://github.com/rust-unofficial/awesome-rust` | **Libraries → Document processing** (or **WebAssembly**) | `- [lambda-pdf](https://github.com/luisfelipeluis49/lambda-pdf) — Puppeteer-compatible HTML/CSS-to-PDF engine powered by Rust, Google Skia, Taffy, and rustybuzz compiled to WebAssembly.` |
| `https://github.com/mbasso/awesome-wasm` | **WebAssembly Libraries / Tools** (or **Rust**) | `- [@pdfs/lambda-pdf](https://github.com/luisfelipeluis49/lambda-pdf) - HTML/CSS-to-PDF engine powered by Rust + Google Skia compiled to WebAssembly (2.44 MiB gzipped, zero Chromium).` |
| `https://github.com/irazasyed/awesome-cloudflare` (and `cloudflare/awesome-cloudflare` if active) | **Libraries & Packages** / **Workers** | `- [@pdfs/lambda-pdf](https://github.com/luisfelipeluis49/lambda-pdf) - Rust + Skia WebAssembly HTML-to-PDF engine with a dedicated \`@pdfs/lambda-pdf/workers\` entrypoint (2.44 MiB \`wasm-lite\`, zero \`nodejs_compat\`).` |
| `https://github.com/anaibol/awesome-serverless` | **Tools & Libraries** / **PDF Generation** | `- [@pdfs/lambda-pdf](https://github.com/luisfelipeluis49/lambda-pdf) - Drop-in Puppeteer HTML-to-PDF in 3.72 MB Rust+Skia Wasm (runs on 128 MB AWS Lambda and Cloudflare Workers without Chromium).` |
| `https://github.com/sindresorhus/awesome-nodejs` | **Document** (or **HTML / PDF**) | `- [@pdfs/lambda-pdf](https://github.com/luisfelipeluis49/lambda-pdf) - Lightweight Puppeteer-compatible HTML-to-PDF engine powered by Rust + Skia WebAssembly (zero Chromium).` |
| `https://github.com/denolib/awesome-deno` | **Document / PDF** (or **WebAssembly**) | `- [@pdfs/lambda-pdf](https://jsr.io/@pdfs/lambda-pdf) - Puppeteer-compatible HTML/CSS-to-PDF engine powered by Rust + Skia WebAssembly with zero Chromium or OS fonts.` |
| `https://github.com/alcuadrado/awesome-pdf` (and `https://github.com/pdf-association/pdf-open-source` if open) | **HTML to PDF** / **Libraries** | `- [@pdfs/lambda-pdf](https://github.com/luisfelipeluis49/lambda-pdf) - Rust + Google Skia WebAssembly HTML/CSS-to-PDF engine with Puppeteer API, PDF/A-3b ZUGFeRD/Factur-X, PDF/UA-1, AES-256 R=6, and PAdES signing.` |

#### Reusable Awesome-List PR Description

```markdown
### Add `@pdfs/lambda-pdf`

- **Repository:** https://github.com/luisfelipeluis49/lambda-pdf
- **Package:** https://jsr.io/@pdfs/lambda-pdf (also on npm as `@pdfs/lambda-pdf`)
- **License:** MIT
- **Why it fits:** Active, tested, MIT-licensed HTML/CSS-to-PDF rendering engine powered by Rust + Google Skia + Taffy compiled to WebAssembly (`2.44 MiB` gzipped `wasm-lite` for Cloudflare Workers, `92.1 MB` peak PSS on 128 MB AWS Lambda, zero Chromium binary). Includes full CI, reproducible benchmarks against Puppeteer/Playwright, and a live Wasm playground.
```

### 2.2 Product & Alternative Directories

- **AlternativeTo (`https://alternativeto.net/manage-apps/add-app/`):**
  - List `@pdfs/lambda-pdf` as an open-source (MIT), self-hosted/serverless alternative to:
    1. **Puppeteer** (for PDF generation)
    2. **wkhtmltopdf** (deprecated/archived WebKit binary — huge high-intent search volume!)
    3. **WeasyPrint** (Python/Cairo/Pango — heavy native deps on Lambda)
    4. **Gotenberg**, **Browserless**, **PDFShift**, **DocRaptor**
  - Short description: *"Lightweight, Puppeteer-compatible HTML/CSS-to-PDF engine powered by Rust and Google Skia compiled to WebAssembly. Generates vector PDFs (with Tailwind CSS v3/v4, SVG, PDF/A-3b ZUGFeRD/Factur-X, AES-256 encryption) in 128 MB AWS Lambda, Cloudflare Workers, Node.js, Deno, and Bun — without headless Chromium."*
- **Product Hunt (`https://www.producthunt.com/posts/new`):**
  - Tagline (<=60 chars): `Drop-in Puppeteer HTML-to-PDF in 2.4 MiB Rust + Skia Wasm` (57 chars)
  - Topics: `Developer Tools`, `Open Source`, `WebAssembly`, `SaaS`, `APIs`
  - First gallery image: Side-by-side benchmark card (4.7× faster, 75× smaller, 91% cheaper, 128 MB Lambda). Second image: Interactive Browser Playground GIF. Third image: Cloudflare Workers / AWS Lambda 10-line code snippet.
- **Uneed (`https://www.uneed.best/submit-a-tool`) & Fazier (`https://fazier.com/submit`):**
  - Category: `Developer Tools` / `Open Source`
  - Free-tier friendly indie launches that generate clean dofollow backlinks and early developer signups.

---

## 3. High-Intent Niche Communities & Creators

### 3.1 EU E-Invoicing / ZUGFeRD / Factur-X Communities (High Commercial Intent)

European SaaS, ERP, and accounting teams are actively migrating right now ahead of mandatory B2B e-invoicing deadlines:
- **Germany (Wachstumschancengesetz):** B2B e-invoice reception mandatory since **January 1, 2025**; issuance mandatory for revenue >€800k from **January 1, 2027**, and all B2B from **January 1, 2028** (ZUGFeRD 2.x / EN 16931 PDF/A-3b + XML).
- **France (Réforme Facture Électronique):** Mandatory reception for all businesses & issuance for large/mid-cap companies from **September 1, 2026**; SMEs/micro-enterprises from **September 1, 2027** (Factur-X EN 16931 PDF/A-3b + `factur-x.xml`).

**Where to share `guides/eu-zugferd-facturx.md`:**
- **GitHub Discussions & Issues (value-first, non-spammy):**
  - **Mustangproject** (`ZUGFeRD/mustangproject`) — share validation compatibility notes (`veraPDF` + Mustang CLI)
  - **Factur-X / ZUGFeRD JS/TS ecosystem** (developers asking how to produce PDF/A-3b without Ghostscript + LibreOffice + Chromium containers)
- **German & French Developer Communities:**
  - `r/de_EDV`, `r/Finanzen` (tech founders), `r/programmation` (France), Hacker News EU threads, Indie Hackers EU SaaS groups
  - LinkedIn hashtags: `#FacturX`, `#ZUGFeRD`, `#EN16931`, `#ERechnung`, `#PDFA3`
- **Standards Bodies / Resource Lists:**
  - **FeRD (Forum elektronische Rechnung Deutschland)** — `https://www.ferd-net.de/` (list of ZUGFeRD-capable tools/libraries)
  - **FNFE-MPE (Forum National de la Facture Électronique, France)** — `https://fnfe-mpe.org/factur-x/`

### 3.2 Serverless, Edge & Runtime Discords / Communities

Always post in the designated `#showcase`, `#projects`, or `#built-with-*` channel — never in `#general`.

| Community | Channel / Venue | Best Angle |
|---|---|---|
| **Cloudflare Developers Discord** | `#showcase` / `#workers` | `2.44 MiB` `wasm-lite` fits 3 MiB Free upload cap, zero `nodejs_compat`, `17 ms` warm in `workerd` |
| **Deno Discord** | `#showcase` | First-class `jsr:@pdfs/lambda-pdf` with zero slow types + Deno-powered benchmark & build pipeline |
| **Rust Programming Language Discord** | `#showcase` / `#wasm` | `skia-safe` + `taffy` + `rustybuzz` + `pdf_post.rs` on `wasm32-unknown-emscripten` (`emsdk 4.0.10` + `-fwasm-exceptions` fix) |
| **Hono Discord** (`hono.dev`) | `#showcase` | 15-line Hono + Cloudflare Workers PDF endpoint (`guides/serverless-starters.md`) |
| **SST Discord** (`sst.dev`) | `#showcase` / `#aws` | 128 MB AWS Lambda `arm64` PDF generation without Chromium layers or Docker |
| **Next.js / Vercel Discord** | `#showcase` | App Router `/api/invoice` PDF route with `renderToStaticMarkup` + zero Playwright/Chromium cold-start bloat |
| **Nitro / UnJS Discord** | `#showcase` | Cross-runtime PDF generation across Node, Deno, Bun, Cloudflare Workers |

### 3.3 Developer Advocates & Podcasts (Cold Pitch Only After HN/Dev.to Traction)

Wait until you have social proof (GitHub stars, HN discussion, or live multi-cloud numbers) before emailing:
- **Serverless Podcasts:** *Ready, Set, Cloud* (Allen Helton), *Real-World Serverless* (Yan Cui — huge AWS Lambda INIT billing & cost optimization audience!), *Screaming in the Cloud* (Corey Quinn — loves absurd AWS billing savings like 94% off Chromium Lambda).
- **Web / JS / Rust Podcasts:** *JS Party* / *Changelog*, *Syntax.fm* (Wes Bos & Scott Tolinski — love Wasm demos + Tailwind v4 CSS engines), *Rustacean Station* (Skia-in-Wasm + pure-Rust PDF post-processor).
- **DevRels to Tag Naturally (only when replying or sharing real benchmarks):** Cloudflare Workers DevRel team (`@CloudflareDev`), JSR/Deno team (`@deno_land`, `@jsr_io`), AWS Serverless Heroes.

---

## 4. 7-Day Launch Execution Calendar

### Day 0 — Pre-Flight Checklist (Do Before Posting Anything)
- [ ] Verify `https://luis-silva.me/lambda-pdf/` and `https://luis-silva.me/lambda-pdf/playground.html` load over **HTTPS** cleanly (zero mixed-content warnings, fast playground load, working mobile viewport).
- [ ] Verify both `npm install @pdfs/lambda-pdf` AND `npx jsr add @pdfs/lambda-pdf` / `deno add jsr:@pdfs/lambda-pdf` resolve `v0.8.7` cleanly in a fresh temp directory.
- [ ] Run live cloud benchmarks (`benchmarks/cloud/aws-lambda/` and `benchmarks/cloud/cloudflare-workers/`) and fill in all `[LIVE_*]` placeholders in `marketing/LAUNCH_KIT.md`.
- [ ] Confirm GitHub README badges, OpenGraph preview image, and `skills/migrate-puppeteer-to-lambda-pdf/SKILL.md` link are live.
- [ ] Prepare 2 short screen recordings (15–25s MP4/GIF): (1) Live Playground typing Tailwind CSS -> instant PDF download, (2) Side-by-side terminal race vs Puppeteer.

### Day 1 (Tuesday — Peak Engineering Traffic)
- **13:30 UTC (9:30 AM EDT):** Submit **Show HN** (`https://luis-silva.me/lambda-pdf/`) and immediately post the engineering-first First Comment. Stay online for 4+ hours to reply thoughtfully to every technical question.
- **14:00 UTC:** Publish the **X/Twitter 4-post thread** with the Live Playground demo GIF.
- **16:00 UTC:** Post in **Deno Discord `#showcase`** and **Cloudflare Developers Discord `#showcase`**.

### Day 2 (Wednesday — Rust & Deep-Dive Day)
- **13:00 UTC:** Publish the **Dev.to / Hashnode deep-dive article** (*"How We Fit Google Skia, HarfBuzz, WOFF2, and PDF/A-3b into 2.44 MiB..."*).
- **14:00 UTC:** Post to **`r/rust`** (technical Emscripten / `skia-safe` / Binaryen breakdown).
- **15:00 UTC:** Open the PR to **This Week in Rust** (`rust-lang/this-week-in-rust`) linking the deep-dive article and repo.
- **17:00 UTC:** Submit to **Node Weekly**, **JavaScript Weekly**, **Serverless Status**, **TLDR**, and **Console.dev**.

### Day 3 (Thursday — Serverless & Cloud Day)
- **13:30 UTC:** Post to **`r/aws`** (128 MB Lambda survival + Aug 2025 INIT billing angle).
- **15:00 UTC:** Publish the **LinkedIn post** with real cloud hardware numbers & playground link.
- **16:00 UTC:** Post in **SST Discord** and **Hono Discord** `#showcase`.

### Day 4 (Friday — Cloudflare & TypeScript Day)
- **13:30 UTC:** Post to **`r/CloudFlare`** (`2.44 MiB` `wasm-lite`, zero `nodejs_compat`, honest 10 ms Free CPU note).
- **15:30 UTC:** Post to **`r/typescript`** (JSR + npm dual publishing, zero slow types, ambient `.wasm` declarations).
- **17:00 UTC:** Submit to **Changelog News**, **Pointer.io** (deep-dive link), **Bytes.dev**, and **Web Tools Weekly**.

### Day 5 (Saturday — WebDev Showoff & Directories)
- **14:00 UTC:** Post to **`r/webdev`** (Showoff Saturday: interactive client-side Wasm playground, Tailwind v3/v4, honest visual diff transparency).
- **16:00 UTC:** Submit listings to **AlternativeTo** (Puppeteer, wkhtmltopdf, WeasyPrint) and **Uneed** / **Fazier**.

### Day 6 (Sunday — Awesome Lists & EU E-Invoicing Prep)
- Open clean, guidelines-compliant PRs to `awesome-rust`, `awesome-wasm`, `awesome-cloudflare`, `awesome-serverless`, `awesome-nodejs`, `awesome-deno`, and `awesome-pdf`.
- Review all GitHub issues/feedback gathered from Days 1–5; ship a quick `v0.8.8` patch if any CSS/type edge case popped up (fast maintainer responsiveness converts evaluators into production adopters).

### Day 7 (Monday — Node.js + EU E-Invoicing + Follow-Up)
- **13:30 UTC:** Post to **`r/node`** (drop-in Puppeteer replacement + `Uint8Array.toString("base64")` gotcha).
- **15:00 UTC:** Publish/share `guides/eu-zugferd-facturx.md` as a standalone post for EU SaaS/ERP developers (`#FacturX`, `#ZUGFeRD`, `#EN16931`, `r/de_EDV` / `r/programmation`).
- **17:00 UTC:** Send short follow-up pitches to serverless podcasts (e.g., *Real-World Serverless*, *Screaming in the Cloud*) citing Day 1–6 metrics and community feedback.
