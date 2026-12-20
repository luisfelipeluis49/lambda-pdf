/**
 * Puppeteer-compatible `Browser` class and `launch()` entry point.
 *
 * @module
 */

import { Page } from "./page.ts";
import type {
  AssetSecurityOptions,
  LaunchOptions,
  RenderWarningCallback,
  Viewport,
} from "./types.ts";

const DEFAULT_VIEWPORT: Readonly<Viewport> = { width: 800, height: 600 };
const DEFAULT_TIMEOUT_MS = 30_000;

/**
 * Puppeteer-compatible `Browser` instance managing lightweight {@link Page}
 * instances without spawning any headless browser process.
 */
export class Browser {
  private _connected: boolean = true;
  private _pages: Set<Page> = new Set();
  private _defaultViewport: Viewport | null;
  private _defaultTimeout: number;
  private _security?: AssetSecurityOptions;
  private _onWarning?: RenderWarningCallback;

  /**
   * Creates a new `Browser` instance.
   *
   * Prefer {@link launch} for Puppeteer-compatible usage.
   */
  constructor(options?: LaunchOptions) {
    this._defaultViewport = options?.defaultViewport === undefined
      ? { ...DEFAULT_VIEWPORT }
      : options.defaultViewport;
    this._defaultTimeout = options?.timeout ?? DEFAULT_TIMEOUT_MS;
    this._security = options?.security ? { ...options.security } : undefined;
    this._onWarning = options?.onWarning;
  }

  /**
   * Indicates that the browser is still open and connected.
   */
  get connected(): boolean {
    return this._connected;
  }

  /**
   * Puppeteer-compatible method indicating whether the browser is connected.
   */
  isConnected(): boolean {
    return this._connected;
  }

  /**
   * Creates and returns a new {@link Page} configured with the browser's
   * default viewport and timeout.
   *
   * @throws {Error} If the browser has already been closed.
   */
  newPage(): Promise<Page> {
    if (!this._connected) {
      return Promise.reject(
        new Error(
          "Protocol error: Browser has been closed. Cannot create a new page.",
        ),
      );
    }
    const page = new Page({
      viewport: this._defaultViewport,
      defaultTimeout: this._defaultTimeout,
      security: this._security,
      onWarning: this._onWarning,
    });
    this._pages.add(page);
    return Promise.resolve(page);
  }

  /**
   * Returns an array of all currently open {@link Page} instances.
   */
  pages(): Promise<Page[]> {
    const open: Page[] = [];
    for (const page of this._pages) {
      if (page.isClosed()) {
        this._pages.delete(page);
      } else {
        open.push(page);
      }
    }
    return Promise.resolve(open);
  }

  /**
   * Closes all open pages and disconnects the browser.
   */
  async close(): Promise<void> {
    this._connected = false;
    const toClose = Array.from(this._pages);
    this._pages.clear();
    await Promise.all(toClose.map((page) => page.close()));
  }

  /**
   * Async disposal hook (`await using browser = await launch()`).
   */
  async [Symbol.asyncDispose](): Promise<void> {
    await this.close();
  }
}

/**
 * Launches a lightweight, Puppeteer-compatible {@link Browser} instance backed
 * by WebAssembly and Skia (no Chromium binary required).
 *
 * @param options - Optional Puppeteer-compatible launch options.
 */
export function launch(options?: LaunchOptions): Promise<Browser> {
  return Promise.resolve(new Browser(options));
}
