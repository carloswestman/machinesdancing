// The tabs of one browser share one event stream: 6 tabs against a fake server that counts the
// connections it is held open on. Builds the app into a temporary directory and drives the
// Chromium in $CHROMIUM through playwright-core; skipped when there is none.
import test from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createServer, type ServerResponse } from "node:http";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { AddressInfo } from "node:net";
import { chromium, type BrowserContext, type Page } from "playwright-core";
import { INSTANCE, serveStatic, unprefixed } from "./shoot-routes.ts";

const web = new URL("..", import.meta.url).pathname;
const fixture = JSON.parse(readFileSync(new URL("./readme-fixture.json", import.meta.url), "utf8")) as Record<string, unknown>;
const TABS = 6;

test("6 tabs of one browser share one stream", { skip: process.env.CHROMIUM ? false : "CHROMIUM is not set", timeout: 180_000 }, async () => {
  const dist = mkdtempSync(join(tmpdir(), "one-stream-"));
  execFileSync(join(web, "node_modules/.bin/vite"), ["build", "--outDir", dist, "--emptyOutDir"], { cwd: web, stdio: "pipe" });

  // The fake server: the fixture's reads, and /api/stream as a list of open responses.
  const open = new Set<ServerResponse>();
  const asked: (string | undefined)[] = [];
  let n = 0;
  const log: string[] = [];
  // While set, a request for the stream waits: nobody holds the stream in the meantime.
  let gate: Promise<void> | undefined;
  const serve = (res: ServerResponse, cursor: string | undefined) => {
    res.writeHead(200, { "content-type": "text/event-stream", "cache-control": "no-store" });
    res.write(": open\n\n");
    // As the real server does: what came after the cursor.
    const from = Number(/^r=R(\d+);/.exec(cursor ?? "")?.[1] ?? 0);
    for (const [i, frame] of log.entries()) if (i + 1 > from) res.write(frame);
    open.add(res);
    res.on("close", () => open.delete(res));
  };
  const server = createServer((req, res) => {
    const url = new URL(req.url ?? "/", "http://x");
    // The page's routes are its instance's (`/api/i/main/…`); the fixture's and these are without it.
    const path = unprefixed(url.pathname);
    if (path === "/api/instances") return void res.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify({ instances: [INSTANCE] }));
    if (path === "/api/stream") {
      const cursor = req.headers["last-event-id"] as string | undefined;
      asked.push(cursor);
      void (gate ?? Promise.resolve()).then(() => serve(res, cursor));
      return;
    }
    if (path.startsWith("/api/")) {
      const key = [path + url.search, path].find((k) => Object.hasOwn(fixture, k));
      if (path === "/api/history") return void res.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify({ day: "", truncated: false, cap: 1, count: 0, lines: [], barre: { available: true, lines: [] } }));
      return void res.writeHead(key ? 200 : 404, { "content-type": "application/json" }).end(JSON.stringify(key ? fixture[key] : {}));
    }
    const f = serveStatic(dist, url.pathname);
    res.writeHead(f.status, f.type ? { "content-type": f.type } : {}).end(f.body);
  }).listen(0, "127.0.0.1");
  await new Promise((r) => server.once("listening", r));
  const base = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
  /** One event from regisseur, as the server sends it. */
  const send = (label: string) => {
    const id = `r=R${++n};m=;b=`;
    const data = JSON.stringify({ source: "regisseur", id: `R${n}`, event: { id: `R${n}`, event: "ticket.state", ticket: label, to: "blocked", why: `${label} stuck`, at: new Date().toISOString() } });
    const frame = `id: ${id}\nevent: regisseur\ndata: ${data}\n\n`;
    log.push(frame);
    for (const r of open) r.write(frame);
  };

  const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, args: JSON.parse(process.env.CHROMIUM_ARGS ?? "[]"), headless: true });
  try {
    const ctx: BrowserContext = await browser.newContext();
    const pages: Page[] = [];
    for (let i = 0; i < TABS; i++) {
      const p = await ctx.newPage();
      await p.goto(base + "/", { waitUntil: "domcontentloaded" });
      pages.push(p);
    }
    const count = (p: Page, text: string) => p.evaluate((t) => { const b = document.body.cloneNode(true) as HTMLElement; b.querySelector("section[aria-labelledby=recent-h]")?.remove(); return ((b.textContent ?? "").match(new RegExp(t, "g")) ?? []).length; }, text); // Recent tells a blocked ticket's reason again: not counted
    const until = async (what: string, ok: () => Promise<boolean>, ms = 10_000) => {
      const end = Date.now() + ms;
      while (!(await ok())) {
        assert.ok(Date.now() < end, `timed out: ${what}`);
        await new Promise((r) => setTimeout(r, 100));
      }
    };
    const everyTab = (ps: Page[], f: (p: Page) => Promise<boolean>) => async () => (await Promise.all(ps.map(f))).every(Boolean);

    // Every tab loads its tickets and says live; the server has one stream open.
    await until("tickets and live in every tab", everyTab(pages, async (p) => (await count(p, "csv-export")) > 0 && (await count(p, "\\blive\\b")) > 0));
    assert.equal(open.size, 1, "one stream for 6 tabs");

    // An event sent once reaches every tab once.
    send("first-event");
    await until("first event in every tab", everyTab(pages, async (p) => (await count(p, "first-event stuck")) > 0));
    await new Promise((r) => setTimeout(r, 500));
    for (const p of pages) assert.equal(await count(p, "first-event stuck"), 1);

    // Close the tab holding the stream; one of the others takes over, and an event sent meanwhile reaches the rest once.
    const before = asked.length;
    const holder = pages[0]; // the first to ask for the lock holds it
    let release = () => {};
    gate = new Promise<void>((r) => (release = r));
    await holder.close();
    const rest = pages.slice(1);
    // Nobody holds the stream while the server still sees the old connection: wait for it to go.
    await until("the old stream closed", async () => open.size === 0, 8000);
    await until("the old stream closed", async () => open.size === 0, 8000);
    send("while-away");
    await until("another tab asking for the stream", async () => asked.length > before, 8000);
    gate = undefined;
    release();
    await until("a new holder", async () => open.size === 1, 8000);
    send("after-takeover");
    await until("later events in every remaining tab", everyTab(rest, async (p) => (await count(p, "after-takeover stuck")) > 0));
    await new Promise((r) => setTimeout(r, 500));
    for (const p of rest) {
      for (const label of ["first-event", "while-away", "after-takeover"]) assert.equal(await count(p, `${label} stuck`), 1, `${label} once`);
      assert.ok((await count(p, "\\blive\\b")) > 0, "live after the takeover");
    }
    assert.equal(asked[asked.length - 1]?.startsWith("r=R1;"), true, `resumed from the last id: ${asked[asked.length - 1]}`);
  } finally {
    await browser.close();
    server.closeAllConnections();
    server.close();
    rmSync(dist, { recursive: true, force: true });
  }
});
