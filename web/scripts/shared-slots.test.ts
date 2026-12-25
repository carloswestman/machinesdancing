// Two made-up instances on one host, in a browser: the header's chip counts the slots of every instance (2 / 3 on
// both pages), a queued ticket says why it waits, and the picker marks the instance with a question waiting.
// Builds the app into a temporary directory and drives the Chromium in $CHROMIUM; skipped when there is none.
// With SHOTS=<dir>, it saves a screenshot of each instance's page there.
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
const NAMES = ["acme", "labs"];

const agent = (o: object = {}) => ({ role: "worker", vm: "4c1e9a07", status: "active", turns: 3, tokens: 41000, in_turn: true, budget: { turns: 30, tokens: 5000000, turn_minutes: 60 }, ...o });
// Each instance runs one agent of the host's three slots, and may run one at a time (acme) or two (labs).
const LISTS: Record<string, object> = {
  acme: {
    tickets: [
      { ticket: "csv-export", title: "Export orders as CSV", state: "in-flight", repo: "acme/storefront", role: "worker", agents: [agent()] },
      { ticket: "dark-mode", title: "A dark theme for the shop", state: "queued", repo: "acme/storefront", role: "worker", agents: [], waits: "cap" },
    ],
    slots: { max: 1, used: 1, host: { max: 3, used: 2 } },
    queue: ["dark-mode"],
    work: "https://github.com/acme/work",
  },
  labs: {
    tickets: [
      { ticket: "retry-jobs", title: "Retry failed jobs", state: "in-flight", repo: "labs/jobs", role: "worker", agents: [agent({ vm: "9b2d51c3", in_turn: false, waiting_for_answer: "Retry forever, or give up after five tries?" })] },
    ],
    slots: { max: 2, used: 1, host: { max: 3, used: 2 } },
    queue: [],
    work: "https://github.com/labs/work",
  },
};

test("two instances share one slot count; a queued ticket says why; the picker marks where you're needed", { skip: process.env.CHROMIUM ? false : "CHROMIUM is not set", timeout: 180_000 }, async () => {
  const dist = mkdtempSync(join(tmpdir(), "shared-slots-"));
  execFileSync(join(web, "node_modules/.bin/vite"), ["build", "--outDir", dist, "--emptyOutDir"], { cwd: web, stdio: "pipe" });
  const json = (res: ServerResponse, body: unknown, status = 200) => void res.writeHead(status, { "content-type": "application/json" }).end(JSON.stringify(body));
  const server = createServer((req, res) => {
    const url = new URL(req.url ?? "/", "http://x");
    if (url.pathname === "/api/instances") return json(res, { instances: NAMES });
    const m = /^\/api\/i\/([^/]+)\/(.*)$/.exec(url.pathname);
    if (m && NAMES.includes(m[1])) {
      const [, name, rest] = m;
      if (rest === "stream") {
        res.writeHead(200, { "content-type": "text/event-stream", "cache-control": "no-store" });
        res.write(": open\n\n");
        return;
      }
      if (rest === "tickets") return json(res, LISTS[name]);
      const one = /^tickets\/([^/]+)$/.exec(rest);
      if (one) return json(res, { ticket: (LISTS[name] as { tickets: { ticket: string }[] }).tickets.find((t) => t.ticket === one[1]), work: `https://github.com/${name}/work` });
      if (/^tickets\/[^/]+\/messages$/.test(rest)) return json(res, { messages: [], complete: true });
      if (/^tickets\/[^/]+\/events$/.test(rest)) return json(res, { events: [] });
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
    const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 } });
    const until = async (what: string, ok: () => Promise<boolean> | boolean, ms = 10_000) => {
      const end = Date.now() + ms;
      while (!(await ok())) {
        assert.ok(Date.now() < end, `timed out: ${what}`);
        await new Promise((r) => setTimeout(r, 100));
      }
    };
    const text = (p: Page) => p.evaluate(() => document.body.innerText);
    const chip = (p: Page) => p.locator(".chip", { hasText: /^slots/ }).first();
    const shot = async (p: Page, name: string) => process.env.SHOTS && (await p.screenshot({ path: join(process.env.SHOTS, name) }));

    // Both instances' pages say 2 / 3: the host's slots, not the instance's own 1 / 1 or 1 / 2.
    const a: Page = await ctx.newPage();
    await a.goto(base + "/i/acme/tickets", { waitUntil: "domcontentloaded" });
    await until("acme's chip", async () => /slots 2 \/ 3/.test(await chip(a).innerText().catch(() => "")));
    assert.match((await chip(a).getAttribute("title")) ?? "", /every agent of every instance, on every host/);
    assert.doesNotMatch(await chip(a).innerText(), /1 \/ 1/);
    const b: Page = await ctx.newPage();
    await b.goto(base + "/i/labs/tickets", { waitUntil: "domcontentloaded" });
    await until("labs's chip", async () => /slots 2 \/ 3/.test(await chip(b).innerText().catch(() => "")));

    // A queued ticket says why: acme holds its one slot while the host has one free.
    await until("the reason", async () => /waiting: acme at its cap \(1\)/.test(await text(a)));
    await a.goto(base + "/i/acme/tickets/dark-mode", { waitUntil: "domcontentloaded" });
    await until("the reason on the ticket's page", async () => /waiting: acme at its cap \(1\)/.test(await text(a)));

    // The picker: acme's page marks labs, which has a question waiting; labs's page has no mark, as acme has nothing for you.
    await a.goto(base + "/i/acme/tickets", { waitUntil: "domcontentloaded" });
    const picker = a.getByRole("combobox", { name: "Instance" });
    await until("labs's count", async () => (await picker.locator("option").allTextContents()).includes("labs (1)"));
    assert.deepEqual(await picker.locator("option").allTextContents(), ["acme", "labs (1)"]);
    assert.equal(await a.getByTestId("picker-mark").count(), 1);
    await new Promise((r) => setTimeout(r, 500));
    assert.deepEqual(await b.getByRole("combobox", { name: "Instance" }).locator("option").allTextContents(), ["acme", "labs"]);
    assert.equal(await b.getByTestId("picker-mark").count(), 0);
    await shot(a, "shared-slots-acme.png");
    await shot(b, "shared-slots-labs.png");
  } finally {
    await browser.close();
    server.closeAllConnections();
    server.close();
    rmSync(dist, { recursive: true, force: true });
  }
});
