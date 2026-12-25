// The calm Graph tab in a browser, with made-up data: Needs you at a glance, a summary of what was
// picked (in the address, as `?sel=`), and the ticket's page to read. Builds the app into a temporary
// directory and drives the Chromium in $CHROMIUM through playwright-core; skipped when there is none.
// GRAPH_CALM_SHOTS=DIR also writes the screenshots there (not into the repo).
import test from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createServer, type ServerResponse } from "node:http";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { AddressInfo } from "node:net";
import { chromium, type Page } from "playwright-core";
import { serveStatic, unprefixed } from "./shoot-routes.ts";

const web = new URL("..", import.meta.url).pathname;

const agent = (vm: string, extra: Record<string, unknown> = {}) => ({ role: "worker", vm, status: "active", turns: 4, tokens: 1200, in_turn: vm === "vm-a", host: vm === "vm-a" ? "host-1" : "host-2", ...extra });
const event = (i: number, name: string, extra: Record<string, unknown> = {}) => ({ id: `e${i}`, event: name, at: `2026-12-01T10:0${i}:00Z`, ...extra });

test("the Graph tab: glance, check, read", { skip: process.env.CHROMIUM ? false : "CHROMIUM is not set", timeout: 240_000 }, async () => {
  const dist = mkdtempSync(join(tmpdir(), "graph-calm-"));
  execFileSync(join(web, "node_modules/.bin/vite"), ["build", "--outDir", dist, "--emptyOutDir"], { cwd: web, stdio: "pipe" });
  const now = Date.now();
  const iso = (ms: number) => new Date(ms).toISOString();
  const json = (res: ServerResponse, body: unknown, status = 200) => void res.writeHead(status, { "content-type": "application/json" }).end(JSON.stringify(body));
  const streams = new Set<ServerResponse>();
  const tickets = [
    { ticket: "t1", title: "Calm the graph", state: "in-flight", agents: [agent("vm-a")] },
    { ticket: "t2", title: "Mend the pool", state: "in-flight", agents: [agent("vm-b")] },
  ];
  const events = ["ticket.seen", "turn.started", "turn.ended", "ticket.state", "ticket.state"].map((n, i) =>
    event(i, n, n === "turn.started" || n === "turn.ended" ? { vm: "vm-a", turn: 1, seconds: 30, tokens: 900 } : n === "ticket.state" ? { from: "queued", to: i === 3 ? "in-flight" : "review" } : {}),
  );
  const egress = [
    ...Array.from({ length: 7 }, (_, i) => ({ id: `a${i}`, vm: "vm-a", name: "api.example.test", port: 443, decision: "allow", at: iso(now - 600_000 - i * 1000) })),
    ...Array.from({ length: 3 }, (_, i) => ({ id: `b${i}`, vm: "vm-a", name: "evil.example.test", port: 443, decision: "deny", reason: "not allowed", at: iso(now - 300_000 - i * 1000) })),
  ];
  const server = createServer((req, res) => {
    const url = new URL(req.url ?? "/", "http://x");
    const path = unprefixed(url.pathname);
    // Answers come late and in no set order, as on a slow link: what a test reads must have arrived.
    if (path.startsWith("/api/") && path !== "/api/stream" && path !== "/api/instances" && !req.headers["x-late"]) {
      req.headers["x-late"] = "1";
      return void setTimeout(() => server.emit("request", req, res), 150 + Math.floor(Math.random() * 350));
    }
    if (path === "/api/instances") return json(res, { instances: ["main"] });
    if (path === "/api/stream") {
      res.writeHead(200, { "content-type": "text/event-stream", "cache-control": "no-store" });
      res.write(": open\n\n");
      streams.add(res);
      return;
    }
    if (path === "/api/tickets") return json(res, { tickets, slots: { max: 4, used: 2, hosts: [{ name: "host-1", max: 2, used: 1 }, { name: "host-2", max: 2, used: 1 }] }, queue: [] });
    const m = /^\/api\/tickets\/([^/]+)(\/messages|\/events)?$/.exec(path);
    if (m) {
      const t = tickets.find((x) => x.ticket === m[1]);
      if (!t) return json(res, { error: "no such ticket" }, 404);
      if (m[2] === "/messages") return json(res, { messages: [{ id: "m1", at: iso(now - 90_000), from: `worker:${t.agents[0].vm}`, to: "human", type: "progress", body: { text: "halfway" } }], complete: true });
      if (m[2] === "/events") return json(res, { events });
      return json(res, { ticket: t });
    }
    if (path === "/api/egress") return json(res, { lines: egress.filter((l) => l.vm === url.searchParams.get("vm") || !url.searchParams.get("vm")) });
    if (path === "/api/types") return json(res, { types: {} });
    if (path.startsWith("/api/")) return json(res, { error: "no such route" }, 404);
    const f = serveStatic(dist, url.pathname);
    res.writeHead(f.status, f.type ? { "content-type": f.type } : {}).end(f.body);
  }).listen(0, "127.0.0.1");
  await new Promise((r) => server.once("listening", r));
  const base = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
  const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, args: JSON.parse(process.env.CHROMIUM_ARGS ?? "[]"), headless: true });
  let question = 0;
  const ask = (text: string) => {
    const id = `Q${++question}`;
    const frame = `id: r=;m=${id};b=\nevent: mime\ndata: ${JSON.stringify({ source: "mime", id, event: { id, type: "question", from: "worker:vm-b", to: "human", at: new Date().toISOString(), body: { text } } })}\n\n`;
    for (const r of streams) r.write(frame);
  };
  // A line of barre's from the agent, so that its egress edge has traffic to be picked by.
  const barre = () => {
    const l = { id: `s${++question}`, vm: "vm-a", name: "api.example.test", port: 443, decision: "allow", at: new Date().toISOString() };
    for (const r of streams) r.write(`id: r=;m=;b=${l.id}\nevent: barre\ndata: ${JSON.stringify({ source: "barre", id: l.id, event: l })}\n\n`);
  };
  try {
    for (const [width, height] of [[1280, 900], [390, 844]]) {
      const wide = width > 1000;
      streams.clear();
      const page: Page = await (await browser.newContext({ viewport: { width, height } })).newPage();
      const shot = async (name: string) => void (process.env.GRAPH_CALM_SHOTS && (await page.screenshot({ path: join(process.env.GRAPH_CALM_SHOTS, `${name}-${width}.png`), fullPage: !wide })));
      const until = async (what: string, ok: () => Promise<boolean>) => {
        const end = Date.now() + 10_000;
        while (!(await ok())) {
          assert.ok(Date.now() < end, `${width}: timed out: ${what}`);
          await new Promise((r) => setTimeout(r, 100));
        }
      };
      const sel = () => new URL(page.url()).searchParams.get("sel");
      const back = page.getByRole("button", { name: /^Needs you/ });
      await page.goto(`${base}/i/main/`, { waitUntil: "domcontentloaded" });

      // Glance: Needs you says there is nothing, and there is no Activity.
      await page.getByRole("heading", { name: "Needs you" }).waitFor();
      await page.getByText("Nothing is waiting for you").waitFor();
      assert.equal(await page.getByRole("heading", { name: "Activity" }).count(), 0);
      assert.equal(sel(), null);
      await page.getByRole("button", { name: "t1", exact: true }).waitFor();
      await shot("home");

      // Check: an agent's summary takes the pane, with the last events and the way to the page.
      const history0 = await page.evaluate(() => history.length);
      await page.getByRole("button", { name: "t1", exact: true }).click();
      await until("?sel= of the agent", async () => sel() === "agent:vm-a");
      await page.getByRole("link", { name: /Open ticket/ }).first().waitFor();
      await back.waitFor();
      // What each assertion reads has to have arrived: the host (from the ticket list) and the Timeline's rows.
      await page.getByText("on host-1").waitFor();
      await until("three last events", async () => (await page.locator('[aria-label="Last events"] li').count()) === 3);
      assert.equal(await page.evaluate(() => history.length), history0 + 1, "opening from nothing is one new entry");
      assert.equal(await page.getByRole("heading", { name: "Needs you" }).count(), 0, "the summary replaces Needs you");
      const text = await page.locator("#panel-h").locator("xpath=..").locator("xpath=..").innerText();
      assert.match(text, /in a turn/);
      assert.doesNotMatch(text, /Now/, "Now would only repeat the chip");
      assert.match(text, /worker/);
      assert.match(text, /on host-1/, "the host is named, with more than one");
      const rows = await page.locator('[aria-label="Last events"] li').allInnerTexts();
      assert.equal(rows.length, 3, "the last three events");
      if (wide) {
        const h = await page.locator("section[aria-labelledby=panel-h]").evaluate((e) => e.getBoundingClientRect().height);
        assert.ok(h > height - 80, `the summary fills the pane (${h} of ${height})`);
      }
      await shot("agent");

      // Another node switches the summary, in the same history entry.
      await page.getByRole("button", { name: "t2", exact: true }).click();
      await until("?sel= of the other agent", async () => sel() === "agent:vm-b");
      assert.equal(await page.evaluate(() => history.length), history0 + 1, "switching replaces");
      await page.getByText("on host-2").waitFor();

      // Back closes the summary in one step.
      await page.goBack();
      await until("Needs you after Back", async () => sel() === null);
      await page.getByRole("heading", { name: "Needs you" }).waitFor();

      // A reload keeps the summary; a link opens it.
      await page.getByRole("button", { name: "t1", exact: true }).click();
      await until("the agent again", async () => sel() === "agent:vm-a");
      await page.reload({ waitUntil: "domcontentloaded" });
      await page.getByRole("link", { name: /Open ticket/ }).first().waitFor();
      assert.equal(sel(), "agent:vm-a");

      // A question that arrives while the summary is open is counted on the back button, once.
      assert.equal(await back.innerText(), "← Needs you");
      await until("the stream", async () => streams.size > 0);
      ask("Which way?");
      await until("the count", async () => /· 1$/.test(await back.innerText()));
      await shot("agent-new");

      // An egress summary: the top endpoints and the refusals of the last hour.
      barre();
      await page.getByRole("button", { name: /^egress/ }).first().click();
      await until("?sel= of the egress", async () => sel() === "edge:vm-a:barre");
      const topTable = page.getByRole("table", { name: "Top endpoints" });
      await until("the endpoints and their refusals", async () => {
        const t = await topTable.innerText().catch(() => "");
        return t.includes("evil.example.test") && t.includes("api.example.test");
      });
      const top = await topTable.innerText();
      assert.ok(top.indexOf("api.example.test") < top.indexOf("evil.example.test"), top);
      await until("the refusals of the last hour", async () => /3$/.test(await page.getByText("Refused in the last hour").locator("xpath=..").innerText()));
      await shot("egress");
      await page.getByRole("button", { name: /^All egress/ }).click();
      await page.locator('table[aria-label="Endpoints"]').waitFor();

      // Read: Open ticket goes to the page with its Timeline.
      await back.click();
      await until("closed", async () => sel() === null);
      await page.getByRole("button", { name: "t1", exact: true }).click();
      await page.getByRole("link", { name: /Open ticket/ }).first().click();
      await page.waitForURL(`${base}/i/main/tickets/t1`);
      await page.getByRole("heading", { name: "Timeline" }).waitFor();
      await page.close();
    }
  } finally {
    await browser.close();
    server.closeAllConnections();
    server.close();
    rmSync(dist, { recursive: true, force: true });
  }
});
