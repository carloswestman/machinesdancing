// Two made-up instances in a browser: the picker, the address that keeps the choice, each instance's
// tickets only, a switch that drops the other's selection, and two tabs on two instances that each
// keep their own stream. Builds the app into a temporary directory and drives the Chromium in
// $CHROMIUM through playwright-core; skipped when there is none.
import test from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createServer, type ServerResponse } from "node:http";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { AddressInfo } from "node:net";
import { chromium, type Page } from "playwright-core";
import { serveStatic } from "./shoot-routes.ts";

const web = new URL("..", import.meta.url).pathname;
const NAMES = ["alpha", "beta"];

test("two instances: the picker, each one's tickets, and a stream per instance", { skip: process.env.CHROMIUM ? false : "CHROMIUM is not set", timeout: 180_000 }, async () => {
  const dist = mkdtempSync(join(tmpdir(), "instances-"));
  execFileSync(join(web, "node_modules/.bin/vite"), ["build", "--outDir", dist, "--emptyOutDir"], { cwd: web, stdio: "pipe" });

  const json = (res: ServerResponse, body: unknown, status = 200) => void res.writeHead(status, { "content-type": "application/json" }).end(JSON.stringify(body));
  // The streams held open, by instance, and the lines each has had.
  const open = new Map<string, Set<ServerResponse>>(NAMES.map((n) => [n, new Set()]));
  const log = new Map<string, string[]>(NAMES.map((n) => [n, []]));
  const asked: string[] = [];
  const ticket = (name: string) => ({ ticket: `${name}-1`, title: `${name} work`, state: "queued", agents: [], repo: null, role: "worker" });
  const send = (name: string, label: string) => {
    const n = log.get(name)!.length + 1;
    const data = JSON.stringify({ source: "regisseur", id: `R${n}`, event: { id: `R${n}`, event: "ticket.state", ticket: label, to: "blocked", why: `${label} stuck`, at: new Date().toISOString() } });
    const frame = `id: r=R${n};m=;b=\nevent: regisseur\ndata: ${data}\n\n`;
    log.get(name)!.push(frame);
    for (const r of open.get(name)!) r.write(frame);
  };
  const server = createServer((req, res) => {
    const url = new URL(req.url ?? "/", "http://x");
    if (url.pathname === "/api/instances") return json(res, { instances: NAMES });
    const m = /^\/api\/i\/([^/]+)\/(.*)$/.exec(url.pathname);
    if (m && NAMES.includes(m[1])) {
      const [, name, rest] = m;
      if (rest === "stream") {
        asked.push(url.pathname);
        res.writeHead(200, { "content-type": "text/event-stream", "cache-control": "no-store" });
        res.write(": open\n\n");
        for (const frame of log.get(name)!) res.write(frame);
        open.get(name)!.add(res);
        res.on("close", () => open.get(name)!.delete(res));
        return;
      }
      if (rest === "tickets") return json(res, { tickets: [ticket(name)], slots: { max: 2, used: 0 }, queue: [`${name}-1`], work: `https://github.com/o/${name}-work` });
      if (rest === `tickets/${name}-1`) return json(res, { ticket: ticket(name), work: `https://github.com/o/${name}-work` });
      if (rest === `tickets/${name}-1/messages`) return json(res, { messages: [], complete: true });
      if (rest === `tickets/${name}-1/events`) return json(res, { events: [] });
      if (rest === "types") return json(res, { types: {} });
      if (rest === "history") return json(res, { day: "", truncated: false, cap: 1, count: 0, lines: [], barre: { available: true, lines: [] } });
      if (rest === "egress") return json(res, { lines: [] });
      return json(res, { error: `no ${rest}` }, 404);
    }
    if (url.pathname.startsWith("/api/")) return json(res, { error: "no such route" }, 404);
    const f = serveStatic(dist, url.pathname);
    res.writeHead(f.status, f.type ? { "content-type": f.type } : {}).end(f.body);
  }).listen(0, "127.0.0.1");
  await new Promise((r) => server.once("listening", r));
  const base = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;

  const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, args: JSON.parse(process.env.CHROMIUM_ARGS ?? "[]"), headless: true });
  try {
    const ctx = await browser.newContext({ viewport: { width: 1280, height: 900 } });
    const until = async (what: string, ok: () => Promise<boolean> | boolean, ms = 10_000) => {
      const end = Date.now() + ms;
      while (!(await ok())) {
        assert.ok(Date.now() < end, `timed out: ${what}`);
        await new Promise((r) => setTimeout(r, 100));
      }
    };
    // Without Recent, which tells a blocked ticket's reason a second time.
    const text = (p: Page) => p.evaluate(() => { const b = document.body.cloneNode(true) as HTMLElement; b.querySelector("section[aria-labelledby=recent-h]")?.remove(); return b.textContent ?? ""; });
    const count = async (p: Page, t: string) => (await text(p)).split(t).length - 1;

    // An address from before instances goes to the first, keeping the page; the picker is there.
    const a: Page = await ctx.newPage();
    await a.goto(base + "/tickets", { waitUntil: "domcontentloaded" });
    await a.waitForURL(base + "/i/alpha/tickets");
    const picker = a.getByRole("combobox", { name: "Instance" });
    assert.deepEqual(await picker.locator("option").allTextContents(), NAMES);
    assert.equal(await picker.inputValue(), "alpha");
    await until("alpha's ticket", async () => (await count(a, "alpha-1")) > 0);
    assert.equal(await count(a, "beta-1"), 0, "nothing of beta under alpha");

    // A switch keeps the page: the tickets of beta, and nothing of alpha.
    await picker.selectOption("beta");
    await a.waitForURL(base + "/i/beta/tickets");
    await until("beta's ticket", async () => (await count(a, "beta-1")) > 0);
    assert.equal(await count(a, "alpha-1"), 0, "nothing of alpha under beta");

    // A ticket's page is one instance's: a switch from it goes to the other's tickets, not to a ticket of that name.
    await a.goto(base + "/i/alpha/tickets/alpha-1", { waitUntil: "domcontentloaded" });
    await until("alpha's ticket page", async () => (await count(a, "alpha work")) > 0);
    await a.getByRole("combobox", { name: "Instance" }).selectOption("beta");
    await a.waitForURL(base + "/i/beta/tickets");
    await until("beta's ticket in the list", async () => (await count(a, "beta-1")) > 0);
    assert.equal(await count(a, "alpha work"), 0);

    // Two tabs on two instances: each follows its own stream, and an event of one shows in that tab only.
    const b: Page = await ctx.newPage();
    await a.goto(base + "/i/alpha/", { waitUntil: "domcontentloaded" });
    await b.goto(base + "/i/beta/", { waitUntil: "domcontentloaded" });
    await until("a stream for each instance", () => open.get("alpha")!.size === 1 && open.get("beta")!.size === 1);
    send("alpha", "only-in-alpha");
    await until("the event in alpha's tab", async () => (await count(a, "only-in-alpha stuck")) > 0);
    send("beta", "only-in-beta");
    await until("the event in beta's tab", async () => (await count(b, "only-in-beta stuck")) > 0);
    await new Promise((r) => setTimeout(r, 500));
    assert.equal(await count(a, "only-in-beta"), 0, "alpha's tab has none of beta's");
    assert.equal(await count(b, "only-in-alpha"), 0, "beta's tab has none of alpha's");
    assert.equal(await count(a, "only-in-alpha stuck"), 1);
    assert.equal(await count(b, "only-in-beta stuck"), 1);
    // A second tab on alpha shares alpha's stream: still one connection each.
    const c: Page = await ctx.newPage();
    await c.goto(base + "/i/alpha/", { waitUntil: "domcontentloaded" });
    await until("alpha's event in the new tab", async () => (await count(c, "only-in-alpha")) > 0);
    assert.equal(open.get("alpha")!.size, 1, "one stream for two tabs of alpha");
    assert.equal(open.get("beta")!.size, 1);
    assert.equal(await count(c, "only-in-beta"), 0);
    assert.ok(asked.every((p) => /^\/api\/i\/(alpha|beta)\/stream$/.test(p)), asked.join(" "));
  } finally {
    await browser.close();
    server.closeAllConnections();
    server.close();
    rmSync(dist, { recursive: true, force: true });
  }
});
