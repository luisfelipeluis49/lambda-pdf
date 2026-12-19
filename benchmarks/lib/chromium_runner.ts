/**
 * Zero-dependency native Chrome DevTools Protocol (CDP) PDF runner using
 * Deno's built-in `WebSocket` API.
 *
 * Calls the exact same `Page.printToPDF` CDP method Puppeteer uses internally,
 * requiring zero npm dependencies and zero network access.
 */

import { dirname, join } from "node:path";
import type { PDFOptions } from "../../mod.ts";
import {
  CSS_DPI,
  parseCssLengthToPx,
  resolvePaperDimensionsPx,
  validateScale,
} from "../../src/paper.ts";
import { round2 } from "./stats.ts";

const textDecoder = new TextDecoder("utf-8", { fatal: false });
const WS_URL_RE = /DevTools listening on (ws:\/\/[^\s]+)/;

export interface ChromiumExecutableInfo {
  readonly path: string;
  readonly version: string;
  readonly dirSizeMb: number;
}

export interface ChromiumRenderResult {
  readonly bytes: Uint8Array;
  readonly newPageMs: number;
  readonly setContentMs: number;
  readonly pdfMs: number;
}

interface CdpResponse {
  id?: number;
  method?: string;
  params?: Record<string, unknown>;
  sessionId?: string;
  result?: Record<string, unknown>;
  error?: { code: number; message: string; data?: string };
}

interface PendingCall {
  resolve: (value: Record<string, unknown>) => void;
  reject: (reason: Error) => void;
  timer: number;
}

async function isExecutableFile(path: string): Promise<boolean> {
  try {
    const stat = await Deno.stat(path);
    return stat.isFile;
  } catch {
    return false;
  }
}

async function findPlaywrightHeadlessShells(): Promise<string[]> {
  const home = Deno.env.get("HOME") ?? "/root";
  const cacheDir = join(home, ".cache", "ms-playwright");
  const candidates: string[] = [];
  try {
    for await (const entry of Deno.readDir(cacheDir)) {
      if (
        entry.isDirectory &&
        entry.name.startsWith("chromium_headless_shell-")
      ) {
        const exe = join(
          cacheDir,
          entry.name,
          "chrome-headless-shell-linux64",
          "chrome-headless-shell",
        );
        if (await isExecutableFile(exe)) {
          candidates.push(exe);
        }
      }
    }
  } catch {
    // Playwright cache directory absent.
  }
  candidates.sort().reverse();
  return candidates;
}

async function measureDirSizeMb(executablePath: string): Promise<number> {
  try {
    const resolved = await Deno.realPath(executablePath);
    const dir = dirname(resolved);
    const out = await new Deno.Command("du", {
      args: ["-sb", dir],
      stdout: "piped",
      stderr: "piped",
    }).output();
    if (!out.success) {
      return 0;
    }
    const firstToken = textDecoder.decode(out.stdout).trim().split(/\s+/)[0];
    const bytes = Number.parseInt(firstToken, 10);
    if (!Number.isFinite(bytes) || bytes <= 0) {
      return 0;
    }
    return round2(bytes / (1024 * 1024));
  } catch {
    return 0;
  }
}

async function readChromiumVersion(executablePath: string): Promise<string> {
  try {
    const out = await new Deno.Command(executablePath, {
      args: ["--version"],
      stdout: "piped",
      stderr: "piped",
    }).output();
    if (!out.success) {
      return "unknown";
    }
    const line = textDecoder.decode(out.stdout).trim().split("\n")[0];
    return line || "unknown";
  } catch {
    return "unknown";
  }
}

/**
 * Locates the best available local Chromium/Chrome binary, preferring
 * `CHROME_PATH`, then Playwright's `chrome-headless-shell`, then system Chrome.
 */
export async function findChromiumExecutable(): Promise<
  ChromiumExecutableInfo
> {
  const candidates: string[] = [];

  const envPath = Deno.env.get("CHROME_PATH");
  if (envPath && envPath.trim().length > 0) {
    candidates.push(envPath.trim());
  }

  candidates.push(...await findPlaywrightHeadlessShells());
  candidates.push(
    "/usr/bin/google-chrome",
    "/usr/bin/google-chrome-stable",
    "/usr/bin/chromium",
    "/usr/bin/chromium-browser",
  );

  for (const candidate of candidates) {
    if (await isExecutableFile(candidate)) {
      const [version, dirSizeMb] = await Promise.all([
        readChromiumVersion(candidate),
        measureDirSizeMb(candidate),
      ]);
      return { path: candidate, version, dirSizeMb };
    }
  }

  throw new Error(
    "No Chromium/Chrome executable found. Checked CHROME_PATH, Playwright chrome-headless-shell, and standard /usr/bin locations.",
  );
}

function decodeBase64(b64: string): Uint8Array {
  const binary = atob(b64);
  const len = binary.length;
  const bytes = new Uint8Array(len);
  for (let i = 0; i < len; i++) {
    bytes[i] = binary.charCodeAt(i);
  }
  return bytes;
}

function translatePdfOptionsToCdp(
  options: PDFOptions,
): Record<string, unknown> {
  // CDP expects portrait paperWidth/paperHeight and swaps them when `landscape`
  // is true, so resolve dimensions with `landscape: false` to avoid double-swap.
  const paperPx = resolvePaperDimensionsPx({ ...options, landscape: false });
  const scale = validateScale(options.scale);
  const margin = options.margin;

  const marginTopIn = parseCssLengthToPx(margin?.top, 0) / CSS_DPI;
  const marginRightIn = parseCssLengthToPx(margin?.right, 0) / CSS_DPI;
  const marginBottomIn = parseCssLengthToPx(margin?.bottom, 0) / CSS_DPI;
  const marginLeftIn = parseCssLengthToPx(margin?.left, 0) / CSS_DPI;

  return {
    landscape: options.landscape === true,
    displayHeaderFooter: options.displayHeaderFooter === true,
    printBackground: options.printBackground === true,
    scale,
    paperWidth: paperPx.widthPx / CSS_DPI,
    paperHeight: paperPx.heightPx / CSS_DPI,
    marginTop: marginTopIn,
    marginBottom: marginBottomIn,
    marginLeft: marginLeftIn,
    marginRight: marginRightIn,
    pageRanges: options.pageRanges ?? "",
    headerTemplate: options.headerTemplate ?? "",
    footerTemplate: options.footerTemplate ?? "",
    preferCSSPageSize: options.preferCSSPageSize === true,
    generateTaggedPDF: options.tagged ?? true,
    generateDocumentOutline: options.outline === true,
    transferMode: "ReturnAsBase64",
  };
}

async function readDevToolsWsUrl(
  stderrStream: ReadableStream<Uint8Array>,
  timeoutMs: number,
): Promise<string> {
  const reader = stderrStream.getReader();
  let buffer = "";
  let settled = false;

  const drainTail = async () => {
    try {
      while (true) {
        const { done } = await reader.read();
        if (done) {
          break;
        }
      }
    } catch {
      // Stream closed when process exits.
    } finally {
      reader.releaseLock();
    }
  };

  return await new Promise<string>((resolve, reject) => {
    const timer = setTimeout(() => {
      if (!settled) {
        settled = true;
        reject(
          new Error(
            `Timed out waiting for Chrome DevTools WebSocket URL after ${timeoutMs}ms. stderr:\n${
              buffer.slice(-1000)
            }`,
          ),
        );
      }
    }, timeoutMs);

    (async () => {
      try {
        while (true) {
          const { value, done } = await reader.read();
          if (done) {
            if (!settled) {
              settled = true;
              clearTimeout(timer);
              reject(
                new Error(
                  `Chrome exited before emitting DevTools WebSocket URL. stderr:\n${
                    buffer.slice(-1000)
                  }`,
                ),
              );
            }
            reader.releaseLock();
            return;
          }
          buffer += textDecoder.decode(value, { stream: true });
          const match = WS_URL_RE.exec(buffer);
          if (match && !settled) {
            settled = true;
            clearTimeout(timer);
            resolve(match[1]);
            // Continue draining stderr in background so Chrome never blocks on a full pipe.
            void drainTail();
            return;
          }
          if (buffer.length > 65536) {
            buffer = buffer.slice(-16384);
          }
        }
      } catch (err) {
        if (!settled) {
          settled = true;
          clearTimeout(timer);
          reject(err instanceof Error ? err : new Error(String(err)));
        }
      }
    })();
  });
}

async function openWebSocket(
  wsUrl: string,
  timeoutMs: number,
): Promise<WebSocket> {
  return await new Promise<WebSocket>((resolve, reject) => {
    const ws = new WebSocket(wsUrl);
    let settled = false;

    const timer = setTimeout(() => {
      if (!settled) {
        settled = true;
        try {
          ws.close();
        } catch {
          // Ignore close error on timeout.
        }
        reject(new Error(`Timed out connecting to CDP WebSocket: ${wsUrl}`));
      }
    }, timeoutMs);

    ws.onopen = () => {
      if (!settled) {
        settled = true;
        clearTimeout(timer);
        resolve(ws);
      }
    };

    ws.onerror = () => {
      if (!settled) {
        settled = true;
        clearTimeout(timer);
        reject(new Error(`Failed to connect to CDP WebSocket: ${wsUrl}`));
      }
    };
  });
}

/**
 * Minimal Chrome DevTools Protocol browser handle tailored for deterministic,
 * low-overhead HTML-to-PDF rendering.
 */
export class CdpBrowser {
  readonly #process: Deno.ChildProcess;
  readonly #ws: WebSocket;
  readonly #pending = new Map<number, PendingCall>();
  readonly #stdoutDrain: Promise<void>;
  #nextId = 1;
  #closed = false;

  private constructor(
    process: Deno.ChildProcess,
    ws: WebSocket,
    stdoutDrain: Promise<void>,
  ) {
    this.#process = process;
    this.#ws = ws;
    this.#stdoutDrain = stdoutDrain;

    this.#ws.onmessage = (event: MessageEvent) => {
      if (typeof event.data !== "string") {
        return;
      }
      let msg: CdpResponse;
      try {
        msg = JSON.parse(event.data) as CdpResponse;
      } catch {
        return;
      }

      if (typeof msg.id === "number") {
        const call = this.#pending.get(msg.id);
        if (!call) {
          return;
        }
        this.#pending.delete(msg.id);
        clearTimeout(call.timer);
        if (msg.error) {
          call.reject(
            new Error(
              `CDP error (${msg.error.code}): ${msg.error.message}${
                msg.error.data ? ` [${msg.error.data}]` : ""
              }`,
            ),
          );
        } else {
          call.resolve(msg.result ?? {});
        }
      }
    };

    this.#ws.onclose = () => {
      this.#rejectAllPending(new Error("CDP WebSocket closed."));
    };
  }

  /** PID of the spawned Chromium browser root process. */
  get pid(): number {
    return this.#process.pid;
  }

  /**
   * Launches a headless Chromium/Chrome process and attaches over CDP WebSocket.
   */
  static async launch(
    executablePath: string,
    tmpDir: string,
    launchTimeoutMs = 15_000,
  ): Promise<CdpBrowser> {
    await Deno.mkdir(tmpDir, { recursive: true });

    const isHeadlessShell = executablePath.includes("headless-shell") ||
      executablePath.includes("headless_shell");
    const headlessFlag = isHeadlessShell ? "--headless" : "--headless=new";

    const args = [
      headlessFlag,
      "--no-sandbox",
      "--disable-setuid-sandbox",
      "--disable-dev-shm-usage",
      "--disable-gpu",
      "--disable-software-rasterizer",
      "--disable-extensions",
      "--disable-background-networking",
      "--disable-sync",
      "--disable-default-apps",
      "--no-first-run",
      "--mute-audio",
      "--remote-debugging-port=0",
      `--user-data-dir=${tmpDir}`,
      "about:blank",
    ];

    const cmd = new Deno.Command(executablePath, {
      args,
      stdout: "piped",
      stderr: "piped",
      stdin: "null",
    });

    const child = cmd.spawn();
    const stdoutDrain = child.stdout.pipeTo(
      new WritableStream<Uint8Array>({
        write() {
          // Discard stdout to keep pipe drained.
        },
      }),
    ).catch(() => {
      // Ignore stream cancellation on exit.
    });

    try {
      const wsUrl = await readDevToolsWsUrl(child.stderr, launchTimeoutMs);
      const ws = await openWebSocket(wsUrl, launchTimeoutMs);
      return new CdpBrowser(child, ws, stdoutDrain);
    } catch (err) {
      try {
        child.kill("SIGKILL");
      } catch {
        // Process already exited.
      }
      await child.status.catch(() => undefined);
      await stdoutDrain;
      throw err;
    }
  }

  #rejectAllPending(err: Error): void {
    for (const [id, call] of this.#pending) {
      clearTimeout(call.timer);
      call.reject(err);
      this.#pending.delete(id);
    }
  }

  #send(
    method: string,
    params: Record<string, unknown> = {},
    sessionId?: string,
    timeoutMs = 30_000,
  ): Promise<Record<string, unknown>> {
    if (this.#closed || this.#ws.readyState !== WebSocket.OPEN) {
      return Promise.reject(new Error(`CDP session closed before ${method}.`));
    }
    const id = this.#nextId++;
    const payload: Record<string, unknown> = { id, method, params };
    if (sessionId) {
      payload.sessionId = sessionId;
    }

    return new Promise<Record<string, unknown>>((resolve, reject) => {
      const timer = setTimeout(() => {
        if (this.#pending.delete(id)) {
          reject(
            new Error(`CDP command ${method} timed out after ${timeoutMs}ms.`),
          );
        }
      }, timeoutMs);

      this.#pending.set(id, { resolve, reject, timer });
      try {
        this.#ws.send(JSON.stringify(payload));
      } catch (err) {
        clearTimeout(timer);
        this.#pending.delete(id);
        reject(err instanceof Error ? err : new Error(String(err)));
      }
    });
  }

  /**
   * Opens a fresh page target, injects HTML, emulates the requested media type,
   * renders a PDF via `Page.printToPDF`, and closes the target cleanly.
   */
  async renderPdf(
    html: string,
    options: PDFOptions = {},
    mediaType: "print" | "screen" = "print",
  ): Promise<ChromiumRenderResult> {
    const timeoutMs = options.timeout && options.timeout > 0
      ? options.timeout
      : 30_000;

    const tPage0 = performance.now();
    const createRes = await this.#send(
      "Target.createTarget",
      {
        url: "about:blank",
      },
      undefined,
      timeoutMs,
    );
    const targetId = createRes.targetId as string;

    try {
      const attachRes = await this.#send(
        "Target.attachToTarget",
        {
          targetId,
          flatten: true,
        },
        undefined,
        timeoutMs,
      );
      const sessionId = attachRes.sessionId as string;

      await this.#send("Page.enable", {}, sessionId, timeoutMs);
      await this.#send(
        "Emulation.setEmulatedMedia",
        { media: mediaType },
        sessionId,
        timeoutMs,
      );
      const newPageMs = performance.now() - tPage0;

      const tContent0 = performance.now();
      const frameTreeRes = await this.#send(
        "Page.getFrameTree",
        {},
        sessionId,
        timeoutMs,
      );
      const frameTree = frameTreeRes.frameTree as {
        frame: { id: string };
      };
      const frameId = frameTree.frame.id;

      await this.#send(
        "Page.setDocumentContent",
        { frameId, html },
        sessionId,
        timeoutMs,
      );

      // Ensure document load and embedded webfont readiness (bounded to 2s).
      await this.#send(
        "Runtime.evaluate",
        {
          expression: `
            new Promise((resolve) => {
              const done = () => resolve(true);
              const timer = setTimeout(done, 2000);
              const finish = () => {
                if (document.fonts && document.fonts.ready) {
                  document.fonts.ready.then(() => { clearTimeout(timer); done(); }, () => { clearTimeout(timer); done(); });
                } else {
                  clearTimeout(timer);
                  done();
                }
              };
              if (document.readyState === "complete") {
                finish();
              } else {
                window.addEventListener("load", finish, { once: true });
              }
            })
          `,
          awaitPromise: true,
          returnByValue: true,
        },
        sessionId,
        timeoutMs,
      );
      const setContentMs = performance.now() - tContent0;

      const tPdf0 = performance.now();
      const cdpOptions = translatePdfOptionsToCdp(options);
      const pdfRes = await this.#send(
        "Page.printToPDF",
        cdpOptions,
        sessionId,
        timeoutMs,
      );
      const base64Data = pdfRes.data as string;
      const bytes = decodeBase64(base64Data);
      const pdfMs = performance.now() - tPdf0;

      return {
        bytes,
        newPageMs: round2(newPageMs),
        setContentMs: round2(setContentMs),
        pdfMs: round2(pdfMs),
      };
    } finally {
      await this.#send("Target.closeTarget", { targetId }, undefined, 5_000)
        .catch(() => undefined);
    }
  }

  /**
   * Gracefully shuts down Chromium via `Browser.close`, falling back to
   * `SIGTERM`/`SIGKILL` so no stray processes remain.
   */
  async close(): Promise<void> {
    if (this.#closed) {
      return;
    }

    if (this.#ws.readyState === WebSocket.OPEN) {
      await this.#send("Browser.close", {}, undefined, 2_500).catch(
        () => undefined,
      );
    }

    this.#closed = true;
    this.#rejectAllPending(new Error("CDP browser closed."));

    try {
      if (
        this.#ws.readyState === WebSocket.OPEN ||
        this.#ws.readyState === WebSocket.CONNECTING
      ) {
        this.#ws.close();
      }
    } catch {
      // Ignore WebSocket close error.
    }

    const exitedCleanly = await Promise.race([
      this.#process.status.then(() => true).catch(() => true),
      new Promise<boolean>((resolve) =>
        setTimeout(() => resolve(false), 1_500)
      ),
    ]);

    if (!exitedCleanly) {
      try {
        this.#process.kill("SIGTERM");
      } catch {
        // Process already exited.
      }
      const exitedAfterTerm = await Promise.race([
        this.#process.status.then(() => true).catch(() => true),
        new Promise<boolean>((resolve) =>
          setTimeout(() => resolve(false), 1_500)
        ),
      ]);
      if (!exitedAfterTerm) {
        try {
          this.#process.kill("SIGKILL");
        } catch {
          // Process already exited.
        }
        await this.#process.status.catch(() => undefined);
      }
    }

    await this.#stdoutDrain;
  }
}
