// The thread in a browser, with made-up data: it opens at the newest, stays where the reader is when a
// message arrives while they have scrolled up, and follows when they are at the bottom. Builds the app into a
// temporary directory and drives the Chromium in $CHROMIUM; skipped when there is none. A new message comes
// with the page's own 15 s refresh, so this takes about half a minute.
import test from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createServer } from "node:http";
import { mkdtempSync, readFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { AddressInfo } from "node:net";
import { chromium } from "playwright-core";
import { INSTANCE, serveStatic, unprefixed } from "./shoot-routes.ts";

const web = new URL("..", import.meta.url).pathname;
const fixture = JSON.parse(readFileSync(new URL("./readme-fixture.json", import.meta.url), "utf8")) as Record<string, unknown>;

test("the thread opens at the newest, stays put when scrolled up, follows at the bottom", { skip: process.env.CHROMIUM ? false : "CHROMIUM is not set", timeout: 180_000 }, async () => {
  const dist = mkdtempSync(join(tmpdir(), "thread-scroll-"));
  execFileSync(join(web, "node_modules/.bin/vite"), ["build", "--outDir", dist, "--emptyOutDir"], { cwd: web, stdio: "pipe" });
  const start = Date.parse("2026-01-15T08:00:00Z");
  const make = (i: number) => ({
    id: `01MAK3Q7ZT${String(i).padStart(16, "0")}`,
    at: new Date(start + i * 60_000).toISOString(),
    from: i % 2 ? "human" : "worker:9b20d5e3",
    to: i % 2 ? "worker:9b20d5e3" : "human",
    type: "note",
    body: { text: `Message number ${i}. ` + "Some words to fill the line. ".repeat(3) },
  });
  let count = 40;
  const server = createServer((req, res) => {
    const url = new URL(req.url ?? "/", "http://x");
    const path = unprefixed(url.pathname);
    const json = (b: unknown, s = 200) => void res.writeHead(s, { "content-type": "application/json" }).end(JSON.stringify(b));
    if (path === "/api/instances") return json({ instances: [INSTANCE] });
    if (path === "/api/stream" || path.endsWith("stream")) return void res.writeHead(200, { "content-type": "text/event-stream" }).write(": open\n\n");
    if (path === "/api/tickets/dark-mode/messages") return json({ messages: Array.from({ length: count }, (_, i) => make(i)) });
    if (path.startsWith("/api/")) {
      const key = [path + url.search, path].find((k) => Object.hasOwn(fixture, k));
      return json(key ? fixture[key] : {}, key ? 200 : 404);
    }
    const f = serveStatic(dist, url.pathname);
    res.writeHead(f.status, f.type ? { "content-type": f.type } : {}).end(f.body);
  }).listen(0, "127.0.0.1");
  await new Promise((r) => server.once("listening", r));
  const base = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
  const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, args: JSON.parse(process.env.CHROMIUM_ARGS ?? "[]"), headless: true });
  try {
    const page = await browser.newPage({ viewport: { width: 1280, height: 900 } });
    await page.goto(base + "/messages/dark-mode", { waitUntil: "domcontentloaded" });
    const list = page.getByRole("list", { name: "Conversation" });
    await list.waitFor({ timeout: 15_000 });
    const view = () => list.evaluate((ol) => {
      const v = ol.closest("[data-radix-scroll-area-viewport]") as HTMLElement;
      return { top: v.scrollTop, gap: v.scrollHeight - v.scrollTop - v.clientHeight, scrolls: v.scrollHeight > v.clientHeight };
    });
    const items = () => list.locator("> li").count();
    const grow = async (to: number) => {
      const before = await items();
      count = to;
      await page.waitForFunction(([n, sel]) => document.querySelectorAll(sel).length > (n as number), [before, 'ol[aria-label="Conversation"] > li'] as const, { timeout: 40_000 });
    };

    const opened = await view();
    assert.ok(opened.scrolls, "the thread is long enough to scroll");
    assert.ok(opened.gap <= 8, `opens at the newest (${opened.gap}px from the bottom)`);

    // Scrolled up: a new message doesn't move the thread.
    await list.evaluate((ol) => void ((ol.closest("[data-radix-scroll-area-viewport]") as HTMLElement).scrollTop = 300));
    await page.waitForTimeout(200);
    const up = await view();
    assert.ok(up.gap > 100);
    await grow(41);
    assert.equal((await view()).top, up.top, "the reader isn't pulled down");

    // At the bottom: it follows.
    await list.evaluate((ol) => { const v = ol.closest("[data-radix-scroll-area-viewport]") as HTMLElement; v.scrollTop = v.scrollHeight; });
    await page.waitForTimeout(200);
    await grow(42);
    await page.waitForTimeout(200);
    assert.ok((await view()).gap <= 8, "follows the newest from the bottom");
  } finally {
    await browser.close();
    server.close();
  }
});
