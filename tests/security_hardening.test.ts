import assert from "node:assert/strict";
import { launch, pdf } from "../mod.ts";
import { collectRemoteAssets } from "../src/assets.ts";
import {
  fetchBytes,
  fetchText,
  isPrivateOrBlockedHost,
  validateAssetUrl,
} from "../src/io.ts";

function toFileUrl(path: string): string {
  const normalized = path.replace(/\\/g, "/");
  return normalized.startsWith("/")
    ? `file://${normalized}`
    : `file:///${normalized}`;
}

Deno.test("SSRF guard: blocks loopback, RFC1918, link-local, IMDS, IPv4-mapped IPv6, and internal hosts", () => {
  const blockedUrls = [
    "http://169.254.169.254/latest/meta-data/",
    "http://127.0.0.1/admin",
    "http://127.0.0.1:8080/health",
    "http://localhost/secret",
    "http://sub.localhost/secret",
    "http://[::1]/secret",
    "http://[::]/secret",
    "http://10.0.0.1/internal",
    "http://172.16.0.1/internal",
    "http://172.31.255.254/internal",
    "http://192.168.1.1/router",
    "http://0.0.0.0/zero",
    "http://[::ffff:169.254.169.254]/latest/meta-data/",
    "http://[::ffff:127.0.0.1]/local",
    "http://[fd00:ec2::254]/latest/meta-data/",
    "http://[fe80::1]/link-local",
    "http://metadata.google.internal/computeMetadata/v1/",
    "http://printer.local/",
    "http://db.internal/",
    "http://0x7f000001/",
    "http://2130706433/",
    "file:///etc/passwd",
    "javascript:alert(1)",
    "ftp://example.com/file.txt",
  ];

  for (const url of blockedUrls) {
    assert.equal(
      validateAssetUrl(url),
      false,
      `Expected URL to be blocked by default: ${url}`,
    );
  }

  // Direct hostname checks (including obfuscated forms)
  assert.equal(isPrivateOrBlockedHost("169.254.169.254"), true);
  assert.equal(isPrivateOrBlockedHost("127.1"), true);
  assert.equal(isPrivateOrBlockedHost("0177.0.0.1"), true);
  assert.equal(isPrivateOrBlockedHost("0x7f000001"), true);
  assert.equal(isPrivateOrBlockedHost("::ffff:a9fe:a9fe"), true);
  assert.equal(isPrivateOrBlockedHost("fd00:ec2::254"), true);
  assert.equal(isPrivateOrBlockedHost("metadata.google.internal."), true);
  assert.equal(isPrivateOrBlockedHost("example.com"), false);
  assert.equal(isPrivateOrBlockedHost("8.8.8.8"), false);

  // Public URLs permitted by default, blocked when allowNetwork is false
  assert.equal(validateAssetUrl("https://example.com/logo.png"), true);
  assert.equal(
    validateAssetUrl("https://example.com/logo.png", { allowNetwork: false }),
    false,
  );

  // Explicit allowlist overrides private IP block only for listed hosts
  assert.equal(
    validateAssetUrl("http://127.0.0.1:9000/a.css", {
      allowedHosts: ["127.0.0.1"],
    }),
    true,
  );
  assert.equal(
    validateAssetUrl("http://169.254.169.254/latest/meta-data/", {
      allowedHosts: ["127.0.0.1"],
    }),
    false,
  );
  assert.equal(
    validateAssetUrl("https://example.com/a.css", {
      allowedHosts: ["127.0.0.1"],
    }),
    false,
  );

  // Explicit allowFileAccess opt-in
  assert.equal(
    validateAssetUrl("file:///tmp/invoice.html", { allowFileAccess: true }),
    true,
  );
});

Deno.test("SSRF & DoS integration: allowlisted local server, redirect blocking, and streaming maxAssetBytes", async () => {
  const server = Deno.serve(
    { hostname: "127.0.0.1", port: 0, onListen: () => {} },
    (req) => {
      const { pathname } = new URL(req.url);
      if (pathname === "/page.html") {
        return new Response(
          `<!doctype html><html><head><link rel="stylesheet" href="/style.css"></head><body><h1>Allowlisted OK</h1></body></html>`,
          { headers: { "content-type": "text/html; charset=utf-8" } },
        );
      }
      if (pathname === "/style.css") {
        return new Response("h1 { color: #1d4ed8; }", {
          headers: { "content-type": "text/css; charset=utf-8" },
        });
      }
      if (pathname === "/redirect-imds") {
        return new Response(null, {
          status: 302,
          headers: { location: "http://169.254.169.254/latest/meta-data/" },
        });
      }
      if (pathname === "/hop-1") {
        return new Response(null, {
          status: 302,
          headers: { location: "/hop-2" },
        });
      }
      if (pathname === "/hop-2") {
        return new Response(null, {
          status: 302,
          headers: { location: "/hop-3" },
        });
      }
      if (pathname === "/hop-3") {
        return new Response("hopped too far");
      }
      if (pathname === "/large-cl") {
        const body = new Uint8Array(4096);
        return new Response(body, {
          headers: {
            "content-type": "application/octet-stream",
            "content-length": String(body.byteLength),
          },
        });
      }
      if (pathname === "/large-stream") {
        const stream = new ReadableStream<Uint8Array>({
          start(controller) {
            for (let i = 0; i < 8; i++) {
              controller.enqueue(new Uint8Array(512).fill(65));
            }
            controller.close();
          },
        });
        return new Response(stream, {
          headers: { "content-type": "application/octet-stream" },
        });
      }
      return new Response("not found", { status: 404 });
    },
  );
  const port = server.addr.port;
  const base = `http://127.0.0.1:${port}`;

  try {
    // 1. Default policy blocks loopback goto() and addStyleTag({ url })
    const defaultBrowser = await launch();
    try {
      const page = await defaultBrowser.newPage();
      await assert.rejects(
        () => page.goto(`${base}/page.html`),
        /Blocked network fetch/i,
      );
      await assert.rejects(
        () => page.addStyleTag({ url: `${base}/style.css` }),
        /Blocked network fetch/i,
      );
    } finally {
      await defaultBrowser.close();
    }

    // 2. Explicit allowedHosts permits 127.0.0.1 goto, addStyleTag, and subresources
    const allowedSecurity = { allowedHosts: ["127.0.0.1"] as const };
    const browser = await launch({ security: allowedSecurity });
    try {
      const page = await browser.newPage();
      await page.goto(`${base}/page.html`);
      assert.equal(page.url(), `${base}/page.html`);
      await page.addStyleTag({ url: `${base}/style.css` });
      const pdfBytes = await page.pdf({
        format: "A4",
        printBackground: true,
      });
      assert.equal(
        new TextDecoder().decode(pdfBytes.subarray(0, 5)),
        "%PDF-",
      );

      // Redirect to IMDS 169.254.169.254 MUST be blocked even from allowlisted host!
      await assert.rejects(
        () => page.goto(`${base}/redirect-imds`),
        /Blocked redirect/i,
      );

      // setContent() MUST reset page.url() back to about:blank
      await page.setContent("<p>Fresh untrusted HTML</p>");
      assert.equal(page.url(), "about:blank");
    } finally {
      await browser.close();
    }

    // 3. Redirect limit enforcement
    await assert.rejects(
      () =>
        fetchText(`${base}/hop-1`, undefined, {
          allowedHosts: ["127.0.0.1"],
          maxRedirects: 1,
        }),
      /Exceeded maximum redirect count/i,
    );

    // 4. Streaming & Content-Length maxAssetBytes enforcement
    await assert.rejects(
      () =>
        fetchBytes(`${base}/large-cl`, undefined, {
          allowedHosts: ["127.0.0.1"],
          maxAssetBytes: 1024,
        }),
      /exceeds maximum allowed size/i,
    );
    await assert.rejects(
      () =>
        fetchBytes(`${base}/large-stream`, undefined, {
          allowedHosts: ["127.0.0.1"],
          maxAssetBytes: 1024,
        }),
      /exceeds maximum allowed size/i,
    );

    // 5. Subresource asset count cap (maxAssets)
    const manyHtml = `
      <link rel="stylesheet" href="${base}/style.css?i=1">
      <link rel="stylesheet" href="${base}/style.css?i=2">
      <link rel="stylesheet" href="${base}/style.css?i=3">
    `;
    const collected = await collectRemoteAssets(
      manyHtml,
      [],
      "about:blank",
      true,
      undefined,
      { allowedHosts: ["127.0.0.1"], maxAssets: 2, maxConcurrency: 2 },
    );
    assert.equal(collected.extraCss.length, 2);
  } finally {
    await server.shutdown();
  }
});

Deno.test("file:// confinement blocks parent/absolute traversal and setContent() resets page.url()", async () => {
  const rootDir = await Deno.makeTempDir({ prefix: "lambda_pdf_sec_" });
  const subDir = `${rootDir}/doc`;
  await Deno.mkdir(subDir, { recursive: true });

  const secretPath = `${rootDir}/secret.css`;
  const localCssPath = `${subDir}/local.css`;
  const docHtmlPath = `${subDir}/index.html`;

  await Deno.writeTextFile(secretPath, "/* SECRET_OUTSIDE_DIR */");
  await Deno.writeTextFile(localCssPath, "/* LOCAL_ALLOWED_CSS */");
  const docHtml = `<!doctype html>
<html>
<head>
  <link rel="stylesheet" href="local.css">
  <link rel="stylesheet" href="../secret.css">
  <link rel="stylesheet" href="${toFileUrl(secretPath)}">
  <link rel="stylesheet" href="file:///etc/passwd">
</head>
<body><h1>Local Document</h1></body>
</html>`;
  await Deno.writeTextFile(docHtmlPath, docHtml);

  try {
    const docUrl = toFileUrl(docHtmlPath);

    // Confinement allows local.css in same dir, blocks ../secret.css & absolute escapes
    const assets = await collectRemoteAssets(docHtml, [], docUrl, true);
    assert.equal(assets.extraCss.length, 1);
    assert.ok(assets.extraCss[0].includes("LOCAL_ALLOWED_CSS"));
    assert.ok(!assets.extraCss.some((c) => c.includes("SECRET_OUTSIDE_DIR")));

    // After page.goto("file://..."), page.setContent() resets page.url() to "about:blank"
    const browser = await launch();
    try {
      const page = await browser.newPage();
      await page.goto(docUrl);
      assert.equal(page.url(), docUrl);

      await page.setContent(
        `<link rel="stylesheet" href="${
          toFileUrl(localCssPath)
        }"><p>Untrusted</p>`,
      );
      assert.equal(page.url(), "about:blank");

      // With url reset to about:blank, file:// subresources are no longer permitted
      const afterResetAssets = await collectRemoteAssets(
        await page.content(),
        [],
        page.url(),
        true,
      );
      assert.equal(afterResetAssets.extraCss.length, 0);
    } finally {
      await browser.close();
    }
  } finally {
    await Deno.remove(rootDir, { recursive: true }).catch(() => {});
  }
});

Deno.test("Rust/Wasm guards: nested CSS Grid repeat() non-OOM cap & dangerous link URI stripping", async () => {
  const hostileHtml = `<!doctype html>
<html>
<head>
  <style>
    .bomb {
      display: grid;
      grid-template-columns: repeat(64, repeat(64, repeat(64, repeat(64, 1fr))));
      grid-template-rows: repeat(64, repeat(64, 10px));
    }
  </style>
</head>
<body>
  <div class="bomb"><div>Cell A</div><div>Cell B</div></div>
  <p><a href="javascript:alert(1)">XSS Link</a></p>
  <p><a href="file:///etc/passwd">File Link</a></p>
  <p><a href="data:text/html,<h1>x</h1>">Data Link</a></p>
  <p><a href="vbscript:msgbox(1)">VBS Link</a></p>
  <p><a href="https://example.com/safe-doc">Safe Link</a></p>
</body>
</html>`;

  const bytes = await pdf(hostileHtml, { format: "A4" });
  assert.ok(bytes.byteLength > 500, "Expected valid PDF output");
  assert.equal(new TextDecoder().decode(bytes.subarray(0, 5)), "%PDF-");

  const raw = new TextDecoder("latin1").decode(bytes);
  assert.ok(
    raw.includes("https://example.com/safe-doc"),
    "Safe https:// link URI must be emitted",
  );
  assert.ok(
    !raw.includes("javascript:alert"),
    "javascript: URI must never appear in PDF annotations",
  );
  assert.ok(
    !raw.includes("file:///etc/passwd"),
    "file: URI must never appear in PDF annotations",
  );
  assert.ok(
    !raw.includes("vbscript:msgbox"),
    "vbscript: URI must never appear in PDF annotations",
  );
});
