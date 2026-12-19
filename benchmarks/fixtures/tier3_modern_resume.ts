import type { ComplexityFixture } from "../schema.ts";

const html = `<!doctype html>
<html lang="en">
  <head>
    <meta charset="utf-8" />
    <title>Maya Lin — Principal Systems Engineer Resume</title>
    <style>
      * { box-sizing: border-box; }
      body {
        margin: 0;
        padding: 0;
        font-family: sans-serif;
        color: #1e293b;
        font-size: 11.5px;
        line-height: 1.45;
      }
      .screen-only-toolbar {
        display: flex;
        justify-content: space-between;
        align-items: center;
        background: #fef3c7;
        border: 1px solid #f59e0b;
        border-radius: 6px;
        padding: 8px 12px;
        margin-bottom: 12px;
        font-size: 11px;
        color: #92400e;
        font-weight: 700;
      }
      @media print {
        .screen-only-toolbar {
          display: none;
        }
      }
      .resume-grid {
        display: grid;
        grid-template-columns: 200px 1fr;
        gap: 18px;
        align-items: start;
      }
      .sidebar {
        background: #0f172a;
        color: #e2e8f0;
        padding: 18px 14px;
        border-radius: 8px;
      }
      .avatar-monogram {
        background: linear-gradient(135deg, #2563eb, #06b6d4);
        color: #ffffff;
        font-family: serif;
        font-size: 24px;
        font-weight: 700;
        width: 54px;
        height: 54px;
        border-radius: 10px;
        display: flex;
        align-items: center;
        justify-content: center;
        margin-bottom: 12px;
      }
      .name {
        font-family: serif;
        font-size: 21px;
        font-weight: 700;
        color: #ffffff;
        margin: 0 0 4px 0;
      }
      .role {
        font-size: 10px;
        text-transform: uppercase;
        letter-spacing: 1.2px;
        color: #38bdf8;
        font-weight: 700;
        margin-bottom: 14px;
      }
      .side-section {
        margin-top: 14px;
        padding-top: 12px;
        border-top: 1px solid #334155;
      }
      .side-heading {
        font-size: 9.5px;
        text-transform: uppercase;
        letter-spacing: 1.3px;
        color: #94a3b8;
        font-weight: 700;
        margin: 0 0 8px 0;
      }
      .contact-list {
        font-size: 10.5px;
        line-height: 1.55;
      }
      .pill-row {
        display: flex;
        flex-wrap: wrap;
        gap: 6px;
      }
      .skill-pill {
        background: #1e293b;
        border: 1px solid #334155;
        color: #e2e8f0;
        font-size: 9.5px;
        padding: 3px 7px;
        border-radius: 4px;
        font-family: monospace;
      }
      .main-col {
        padding: 4px 2px;
      }
      .section-title {
        font-size: 11px;
        text-transform: uppercase;
        letter-spacing: 1.4px;
        color: #1d4ed8;
        font-weight: 700;
        border-bottom: 2px solid #cbd5e1;
        padding-bottom: 4px;
        margin: 14px 0 8px 0;
      }
      .section-title:first-child {
        margin-top: 0;
      }
      .summary-text {
        font-family: serif;
        font-size: 12px;
        color: #334155;
        margin: 0 0 10px 0;
      }
      .job {
        margin-bottom: 12px;
      }
      .job-header {
        display: flex;
        justify-content: space-between;
        align-items: baseline;
      }
      .job-title {
        font-size: 13px;
        font-weight: 700;
        color: #0f172a;
      }
      .job-dates {
        font-family: monospace;
        font-size: 10px;
        color: #64748b;
      }
      .job-org {
        font-family: serif;
        font-style: italic;
        color: #475569;
        margin-bottom: 4px;
      }
      ul {
        margin: 4px 0 6px 0;
        padding-left: 18px;
      }
      li {
        margin-bottom: 3px;
      }
      code {
        font-family: monospace;
        font-size: 10px;
        background: #e2e8f0;
        color: #0f172a;
        padding: 1px 4px;
        border-radius: 3px;
      }
      .edu-row {
        display: flex;
        justify-content: space-between;
        margin-bottom: 4px;
      }
    </style>
  </head>
  <body>
    <div class="screen-only-toolbar">
      <span>SCREEN_PREVIEW_TOOLBAR — Interactive Web View Active</span>
      <span>Download PDF | Share Link</span>
    </div>

    <div class="resume-grid">
      <aside class="sidebar">
        <div class="avatar-monogram">ML</div>
        <h1 class="name">Maya Lin</h1>
        <div class="role">Principal Systems Engineer</div>

        <div class="side-section">
          <div class="side-heading">Contact</div>
          <div class="contact-list">
            <div>Seattle, WA (Remote)</div>
            <div>maya.lin@example.dev</div>
            <div>github.com/mayalin-sys</div>
            <div>jsr.io/@pdfs/lambda-pdf</div>
          </div>
        </div>

        <div class="side-section">
          <div class="side-heading">Core Stack</div>
          <div class="pill-row">
            <span class="skill-pill">Rust</span>
            <span class="skill-pill">WebAssembly</span>
            <span class="skill-pill">TypeScript</span>
            <span class="skill-pill">Skia 2D</span>
            <span class="skill-pill">Deno</span>
            <span class="skill-pill">AWS Lambda</span>
            <span class="skill-pill">Taffy CSS</span>
            <span class="skill-pill">PDF/UA</span>
          </div>
        </div>

        <div class="side-section">
          <div class="side-heading">Spoken Languages</div>
          <div class="contact-list">
            <div>English &mdash; Native</div>
            <div>Mandarin &mdash; Professional</div>
            <div>Spanish &mdash; Conversational</div>
          </div>
        </div>

        <div class="side-section">
          <div class="side-heading">Certifications</div>
          <div class="contact-list">
            <div>AWS Solutions Architect Pro</div>
            <div>CNCF Cloud Native Security</div>
          </div>
        </div>
      </aside>

      <main class="main-col">
        <div class="section-title">Executive Profile</div>
        <p class="summary-text">
          Systems architect with 11+ years designing deterministic document rendering pipelines,
          high-throughput WebAssembly runtimes, and sub-50ms serverless microservices. Led migrations
          off headless Chromium that cut cloud compute spend by 84% across 40M monthly PDF renders.
        </p>

        <div class="section-title">Professional Experience</div>

        <div class="job">
          <div class="job-header">
            <span class="job-title">Principal Runtime Engineer</span>
            <span class="job-dates">2023 &ndash; PRESENT</span>
          </div>
          <div class="job-org">CloudScale Document Systems &bull; Seattle, WA</div>
          <ul>
            <li>Architected a zero-browser HTML-to-PDF engine compiling Rust + Skia to <code>wasm32-unknown-emscripten</code> under 4.5 MB gzipped.</li>
            <li>Implemented deterministic CSS Grid, Flexbox, and multi-page <code>&lt;thead&gt;</code> pagination:
              <ul>
                <li>Reduced AWS Lambda p95 cold-start latency from 2,100 ms to 95 ms on 256 MB ARM64 functions.</li>
                <li>Eliminated OOM crashes under 128 MB and 256 MB memory tiers with bounded DOM traversal.</li>
              </ul>
            </li>
            <li>Shipped drop-in Puppeteer compatibility for <code>page.pdf()</code>, <code>emulateMediaType()</code>, and tagged PDF outlines.</li>
          </ul>
        </div>

        <div class="job">
          <div class="job-header">
            <span class="job-title">Staff Infrastructure Engineer</span>
            <span class="job-dates">2020 &ndash; 2023</span>
          </div>
          <div class="job-org">Northwind FinTech &bull; San Francisco, CA</div>
          <ul>
            <li>Owned monthly statement generation pipeline producing 18M regulatory PDFs per billing cycle.</li>
            <li>Built automated visual regression suite comparing SSIM, text Jaccard similarity, and PDF structure trees.</li>
            <li>Designed zero-copy streaming uploaders using Web <code>ReadableStream</code> and S3 multipart uploads.</li>
          </ul>
        </div>

        <div class="job">
          <div class="job-header">
            <span class="job-title">Senior Software Engineer</span>
            <span class="job-dates">2016 &ndash; 2020</span>
          </div>
          <div class="job-org">Cascade Cloud Analytics &bull; Bellevue, WA</div>
          <ul>
            <li>Developed distributed query scheduling services in Rust and TypeScript serving 12k RPS.</li>
            <li>Authored internal typography &amp; print-stylesheet guidelines ensuring deterministic pagination across regions.</li>
          </ul>
        </div>

        <div class="section-title">Education</div>
        <div class="edu-row">
          <span><strong>M.S. Computer Science</strong> &mdash; University of Washington</span>
          <span class="job-dates">2014 &ndash; 2016</span>
        </div>
        <div class="edu-row">
          <span><strong>B.S. Electrical Engineering &amp; CS</strong> &mdash; UC Berkeley</span>
          <span class="job-dates">2010 &ndash; 2014</span>
        </div>
      </main>
    </div>
  </body>
</html>`;

export const TIER3_MODERN_RESUME: ComplexityFixture = {
  id: "tier3-modern-resume",
  tier: 3,
  name: "Modern 2-Column Resume / CV",
  category: "Editorial / Typography",
  description:
    "US Letter 2-column CSS Grid resume combining sans, serif, and monospace typography, uppercase letter-spacing, Flexbox skill pills, inline code, nested lists, and @media print vs screen visibility.",
  html,
  pdfOptions: {
    format: "Letter",
    printBackground: true,
    margin: { top: "12mm", right: "12mm", bottom: "12mm", left: "12mm" },
    tagged: true,
  },
  expectedMinPages: 1,
  expectedMaxPages: 2,
  mediaType: "print",
};
