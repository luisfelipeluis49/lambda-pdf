import assert from "node:assert/strict";
import puppeteer, { launch, pdf, type RenderWarning } from "../mod.ts";
import { base64ToBytes, bytesToBase64 } from "../src/io.ts";
import { loadNativeRenderer } from "../native/index.mjs";

// Minimal valid 1x1 red PNG (68 bytes).
const TINY_PNG_BYTES = base64ToBytes(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==",
);

Deno.test("v0.8.7: setExtraHTTPHeaders, setUserAgent, setCookie, and GoToOptions.referer transmit on goto(), addStyleTag(), and subresources", async () => {
  interface RecordedReq {
    path: string;
    authorization: string | null;
    customHeader: string | null;
    userAgent: string | null;
    cookie: string | null;
    referer: string | null;
  }

  const recorded: RecordedReq[] = [];
  const server = Deno.serve(
    { hostname: "127.0.0.1", port: 0, onListen() {} },
    (req) => {
      const url = new URL(req.url);
      recorded.push({
        path: url.pathname,
        authorization: req.headers.get("authorization"),
        customHeader: req.headers.get("x-tenant-id"),
        userAgent: req.headers.get("user-agent"),
        cookie: req.headers.get("cookie"),
        referer: req.headers.get("referer"),
      });

      if (url.pathname === "/app/invoice") {
        return new Response(
          `<!doctype html><html><head>
            <link rel="stylesheet" href="/app/theme.css">
          </head><body>
            <h1>Authenticated Invoice</h1>
            <img src="/app/logo.png" width="24" height="24">
          </body></html>`,
          { headers: { "content-type": "text/html; charset=utf-8" } },
        );
      }
      if (url.pathname === "/app/theme.css") {
        return new Response("h1 { color: #1d4ed8; }", {
          headers: { "content-type": "text/css" },
        });
      }
      if (url.pathname === "/extra.css") {
        return new Response("body { font-size: 14px; }", {
          headers: { "content-type": "text/css" },
        });
      }
      if (url.pathname === "/app/logo.png") {
        return new Response(new Uint8Array(TINY_PNG_BYTES), {
          headers: { "content-type": "image/png" },
        });
      }
      return new Response("Not Found", { status: 404 });
    },
  );

  const port = server.addr.port;
  const baseUrl = `http://127.0.0.1:${port}`;
  const warnings: RenderWarning[] = [];

  try {
    const browser = await launch({
      security: { allowedHosts: ["127.0.0.1"] },
      onWarning: (w) => warnings.push(w),
    });
    assert.equal(browser.isConnected(), true);
    assert.equal(browser.connected, true);

    try {
      const page = await browser.newPage();
      await page.setExtraHTTPHeaders({
        Authorization: "Bearer secret-jwt-123",
        "X-Tenant-Id": "acme-corp",
        Referer: "https://fallback.example/from-extra-headers",
      });
      await page.setUserAgent("LambdaPdfBot/0.8.7");
      await page.setCookie(
        {
          name: "session_id",
          value: "sess_abc",
          url: `${baseUrl}/app/invoice`,
        },
        {
          name: "scoped_app",
          value: "yes",
          domain: "127.0.0.1",
          path: "/app",
        },
        {
          name: "https_only",
          value: "no_send_http",
          domain: "127.0.0.1",
          secure: true,
        },
        {
          name: "expired_tok",
          value: "old",
          domain: "127.0.0.1",
          expires: 1,
        },
        {
          name: "other_domain",
          value: "nope",
          domain: "other.example.com",
        },
      );

      await page.goto(`${baseUrl}/app/invoice`, {
        referer: "https://portal.example/orders/42",
        referrerPolicy: "strict-origin-when-cross-origin",
      });

      await page.addStyleTag({ url: `${baseUrl}/extra.css` });

      const pdfBytes = await page.pdf({ format: "A4", printBackground: true });
      assert.equal(new TextDecoder().decode(pdfBytes.subarray(0, 5)), "%PDF-");
      assert.equal(
        warnings.length,
        0,
        `Unexpected warnings: ${JSON.stringify(warnings)}`,
      );
    } finally {
      await browser.close();
      assert.equal(browser.isConnected(), false);
      assert.equal(browser.connected, false);
    }

    const byPath = new Map(recorded.map((r) => [r.path, r]));
    assert.ok(byPath.has("/app/invoice"), "Expected goto /app/invoice request");
    assert.ok(
      byPath.has("/extra.css"),
      "Expected addStyleTag /extra.css request",
    );
    assert.ok(
      byPath.has("/app/theme.css"),
      "Expected stylesheet /app/theme.css request",
    );
    assert.ok(
      byPath.has("/app/logo.png"),
      "Expected image /app/logo.png request",
    );

    const navReq = byPath.get("/app/invoice")!;
    assert.equal(navReq.authorization, "Bearer secret-jwt-123");
    assert.equal(navReq.customHeader, "acme-corp");
    assert.equal(navReq.userAgent, "LambdaPdfBot/0.8.7");
    assert.equal(
      navReq.referer,
      "https://portal.example/orders/42",
      "GoToOptions.referer must override Referer from setExtraHTTPHeaders",
    );
    assert.ok(navReq.cookie?.includes("session_id=sess_abc"));
    assert.ok(navReq.cookie?.includes("scoped_app=yes"));
    assert.ok(!navReq.cookie?.includes("https_only="));
    assert.ok(!navReq.cookie?.includes("expired_tok="));
    assert.ok(!navReq.cookie?.includes("other_domain="));

    // addStyleTag({ url }) at /extra.css gets session_id (path="/") but NOT scoped_app (path="/app").
    const extraCssReq = byPath.get("/extra.css")!;
    assert.equal(extraCssReq.authorization, "Bearer secret-jwt-123");
    assert.equal(extraCssReq.userAgent, "LambdaPdfBot/0.8.7");
    assert.ok(extraCssReq.cookie?.includes("session_id=sess_abc"));
    assert.ok(!extraCssReq.cookie?.includes("scoped_app="));

    // Subresources under /app/ receive headers, UA, and both matching cookies.
    for (const subPath of ["/app/theme.css", "/app/logo.png"]) {
      const subReq = byPath.get(subPath)!;
      assert.equal(subReq.authorization, "Bearer secret-jwt-123");
      assert.equal(subReq.customHeader, "acme-corp");
      assert.equal(subReq.userAgent, "LambdaPdfBot/0.8.7");
      assert.ok(subReq.cookie?.includes("session_id=sess_abc"));
      assert.ok(subReq.cookie?.includes("scoped_app=yes"));
    }
  } finally {
    await server.shutdown();
  }
});

Deno.test("v0.8.7: setJavaScriptEnabled, setDefaultNavigationTimeout, and onWarning diagnostics on blocked/404 assets", async () => {
  let slowTimerId: ReturnType<typeof setTimeout> | undefined;
  let resolveSlow: (() => void) | undefined;
  const server = Deno.serve(
    { hostname: "127.0.0.1", port: 0, onListen() {} },
    async (req) => {
      const url = new URL(req.url);
      if (url.pathname === "/slow") {
        await new Promise<void>((resolve) => {
          resolveSlow = resolve;
          slowTimerId = setTimeout(resolve, 400);
        });
        return new Response("<h1>Too Slow</h1>");
      }
      if (url.pathname === "/missing.png") {
        return new Response("not found", { status: 404 });
      }
      return new Response("ok");
    },
  );

  const port = server.addr.port;
  const baseUrl = `http://127.0.0.1:${port}`;

  try {
    const launchWarnings: RenderWarning[] = [];
    const browser = await puppeteer.launch({
      onWarning: (w) => launchWarnings.push(w),
    });

    try {
      const page = await browser.newPage();

      // setJavaScriptEnabled(false) is a silent no-op.
      await page.setJavaScriptEnabled(false);
      assert.equal(launchWarnings.length, 0);

      // setJavaScriptEnabled(true) emits a structured warning.
      await page.setJavaScriptEnabled(true);
      assert.equal(launchWarnings.length, 1);
      assert.equal(launchWarnings[0].code, "javascript_unsupported");
      assert.match(launchWarnings[0].message, /Skia/i);

      // setDefaultNavigationTimeout validates bad inputs and enforces timeout on goto().
      assert.throws(() => page.setDefaultNavigationTimeout(-5), RangeError);
      assert.throws(
        () => page.setDefaultNavigationTimeout(Number.NaN),
        RangeError,
      );
      page.setDefaultNavigationTimeout(50);

      await assert.rejects(
        () =>
          page.goto(`${baseUrl}/slow`, {
            security: { allowedHosts: ["127.0.0.1"] },
          }),
        /Timed out after waiting 50ms/i,
      );

      // Blocked SSRF asset emits `asset_blocked` warning without crashing pdf().
      const blockedWarnings: RenderWarning[] = [];
      await page.setContent(
        `<h1>Report</h1><img src="http://169.254.169.254/latest/meta-data/iam">`,
      );
      const bytes1 = await page.pdf({
        format: "A4",
        onWarning: (w) => blockedWarnings.push(w),
      });
      assert.equal(new TextDecoder().decode(bytes1.subarray(0, 5)), "%PDF-");
      assert.equal(blockedWarnings.length, 1);
      assert.equal(blockedWarnings[0].code, "asset_blocked");
      assert.equal(blockedWarnings[0].kind, "image");
      assert.ok(blockedWarnings[0].url?.includes("169.254.169.254"));

      // 404 remote image emits `asset_fetch_failed` warning without crashing pdf().
      const fetchWarnings: RenderWarning[] = [];
      const bytes2 = await pdf(
        `<h1>Missing Image Test</h1><img src="${baseUrl}/missing.png">`,
        {
          format: "A4",
          security: { allowedHosts: ["127.0.0.1"] },
          onWarning: (w) => fetchWarnings.push(w),
        },
      );
      assert.equal(new TextDecoder().decode(bytes2.subarray(0, 5)), "%PDF-");
      assert.equal(fetchWarnings.length, 1);
      assert.equal(fetchWarnings[0].code, "asset_fetch_failed");
      assert.equal(fetchWarnings[0].kind, "image");
      assert.match(fetchWarnings[0].message, /404/);
    } finally {
      await browser.close();
    }
  } finally {
    if (slowTimerId !== undefined) {
      clearTimeout(slowTimerId);
    }
    resolveSlow?.();
    await server.shutdown();
  }
});

Deno.test("v0.8.7: fast bytesToBase64 round-trips large buffers and native loader falls back cleanly", async () => {
  const payload = new Uint8Array(65_537);
  for (let i = 0; i < payload.length; i++) {
    payload[i] = (i * 31 + 7) & 0xff;
  }
  const encoded = bytesToBase64(payload);
  const decoded = base64ToBytes(encoded);
  assert.deepEqual(decoded, payload);

  const missingNative = await loadNativeRenderer({
    addonPath: "./nonexistent_native_addon_for_test.node",
  });
  assert.equal(missingNative, null);
});
