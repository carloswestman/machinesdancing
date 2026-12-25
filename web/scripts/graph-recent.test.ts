// Recent on the Graph tab, in a browser with made-up data: a ticket moving to review adds a line at the top,
// clicking it opens that agent's summary, and a message or an egress line adds nothing.
// GRAPH_RECENT_SHOTS=DIR also writes the screenshots there (not into the repo). Skipped without $CHROMIUM.
import test from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createServer, type ServerResponse } from "node:http";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { AddressInfo } from "node:net";
import { chromium } from "playwright-core";
import { serveStatic, unprefixed } from "./shoot-routes.ts";

const web = new URL("..", import.meta.url).pathname;
const agent = (vm: string) => ({ role: "worker", vm, status: "active", turns: 4, tokens: 1200, in_turn: false });

test("Recent: milestones under Needs you", { skip: process.env.CHROMIUM ? false : "CHROMIUM is not set", timeout: 240_000 }, async () => {
  const dist = mkdtempSync(join(tmpdir(), "graph-recent-"));
  execFileSync(join(web, "node_modules/.bin/vite"), ["build", "--outDir", dist, "--emptyOutDir"], { cwd: web, stdio: "pipe" });
  const json = (res: ServerResponse, body: unknown) => void res.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify(body));
  const streams = new Set<ServerResponse>();
  const tickets = [
    { ticket: "t1", title: "Calm the graph", state: "in-flight", agents: [agent("vm-a")] },
    { ticket: "t2", title: "Mend the pool", state: "in-flight", agents: [agent("vm-b")] },
  ];
  const server = createServer((req, res) => {
    const url = new URL(req.url ?? "/", "http://x");
    const path = unprefixed(url.pathname);
    if (path === "/api/instances") return json(res, { instances: ["main"] });
    if (path === "/api/stream") {
      res.writeHead(200, { "content-type": "text/event-stream", "cache-control": "no-store" });
      res.write(": open\n\n");
      streams.add(res);
      return;
    }
    if (path === "/api/tickets") return json(res, { tickets, slots: { max: 4, used: 2 }, queue: [] });
    const m = /^\/api\/tickets\/([^/]+)(\/messages|\/events)?$/.exec(path);
    if (m) {
      const t = tickets.find((x) => x.ticket === m[1]);
      if (!t) return void res.writeHead(404).end("{}");
      return json(res, m[2] === "/messages" ? { messages: [], complete: true } : m[2] === "/events" ? { events: [] } : { ticket: t });
    }
    if (path === "/api/egress") return json(res, { lines: [] });
    if (path === "/api/types") return json(res, { types: {} });
    if (path.startsWith("/api/")) return void res.writeHead(404).end("{}");
    const f = serveStatic(dist, url.pathname);
    res.writeHead(f.status, f.type ? { "content-type": f.type } : {}).end(f.body);
  }).listen(0, "127.0.0.1");
  await new Promise((r) => server.once("listening", r));
  const base = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
  const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, args: JSON.parse(process.env.CHROMIUM_ARGS ?? "[]"), headless: true });
  let n = 0;
  const send = (source: string, event: Record<string, unknown>) => {
    const id = `L${++n}`;
    const frame = `id: r=${source === "regisseur" ? id : ""};m=${source === "mime" ? id : ""};b=${source === "barre" ? id : ""}\nevent: ${source}\ndata: ${JSON.stringify({ source, id, event: { id, at: new Date().toISOString(), ...event } })}\n\n`;
    for (const r of streams) r.write(frame);
  };
  try {
    for (const [width, height] of [[1280, 900], [390, 844]]) {
      streams.clear();
      const page = await (await browser.newContext({ viewport: { width, height } })).newPage();
      await page.goto(`${base}/i/main/`, { waitUntil: "domcontentloaded" });
      const until = async (what: string, ok: () => Promise<boolean>) => {
        const end = Date.now() + 10_000;
        while (!(await ok())) {
          assert.ok(Date.now() < end, `${width}: timed out: ${what}: ${JSON.stringify(await lines())}`);
          await new Promise((r) => setTimeout(r, 100));
        }
      };
      const lines = () => page.locator("section[aria-labelledby=recent-h] li").allInnerTexts();
      await page.getByRole("heading", { name: "Recent" }).waitFor();
      await page.getByText("Nothing in the last day.").waitFor();
      await until("the stream", async () => streams.size > 0);
      await page.getByRole("button", { name: "t1", exact: true }).waitFor();

      send("regisseur", { event: "ticket.state", ticket: "t2", vm: "vm-b", from: "queued", to: "in-flight" });
      await until("a first line", async () => (await lines()).length === 1);
      send("regisseur", { event: "ticket.state", ticket: "t1", vm: "vm-a", from: "in-flight", to: "review" });
      await until("a second line, at the top", async () => /\nt1 in-flight → review$/.test((await lines())[0] ?? ""));
      assert.equal((await lines()).length, 2);

      // A message, an egress line, a turn and a progress note add nothing.
      send("mime", { type: "progress", from: "worker:vm-a", to: "human", body: { text: "halfway" } });
      send("barre", { vm: "vm-a", name: "api.example.test", port: 443, decision: "allow" });
      send("regisseur", { event: "turn.started", ticket: "t1", vm: "vm-a", turn: 5 });
      await new Promise((r) => setTimeout(r, 600));
      assert.equal((await lines()).length, 2);
      // More lines, to fill it for the screenshots; the newest is on top, and never more than 8.
      send("regisseur", { event: "agent.parked", ticket: "t2", vm: "vm-b", reason: "idle" });
      send("regisseur", { event: "agent.woken", ticket: "t2", vm: "vm-b" });
      send("regisseur", { event: "agent.spawned", ticket: "t3", vm: "vm-l", role: "lead" });
      send("regisseur", { event: "ticket.state", ticket: "t4", from: "review", to: "merged" });
      await until("six lines", async () => (await lines()).length === 6);
      assert.match((await lines())[0], /\nt4 review → merged$/);
      send("regisseur", { event: "ticket.state", ticket: "t5", from: "in-flight", to: "blocked", why: "no budget left" });
      await until("seven lines", async () => (await lines()).length === 7);
      // The glyph and colour of a meaning, as on the Timeline: blocked, and a review that needs the human.
      const glyph = (name: string) => page.locator("section[aria-labelledby=recent-h] li").filter({ hasText: name }).locator("[data-meaning]");
      assert.equal(await glyph("t5").innerText(), "■");
      assert.match((await glyph("t5").getAttribute("class")) ?? "", /text-blocked/);
      assert.match((await glyph("t1").getAttribute("class")) ?? "", /text-human/);
      assert.match((await glyph("t2").first().getAttribute("class")) ?? "", /text-muted/);
      // No entrance animation, and no detail line on a quiet row (the vm id), but the reason of a blocked one.
      assert.equal(await page.locator("section[aria-labelledby=recent-h] li.arrive").count(), 0);
      assert.equal(await page.locator("section[aria-labelledby=recent-h]").getByText("vm-b").count(), 0);
      await page.locator("section[aria-labelledby=recent-h]").getByText("no budget left").waitFor();
      if (process.env.GRAPH_RECENT_SHOTS) await page.screenshot({ path: join(process.env.GRAPH_RECENT_SHOTS, `recent-${width}.png`), fullPage: width < 1000 });

      // A line opens its agent's summary, which takes the pane: Recent is gone.
      await page.locator("section[aria-labelledby=recent-h] li").filter({ hasText: "in-flight → review" }).getByRole("button").click();
      await until("?sel=", async () => new URL(page.url()).searchParams.get("sel") === "agent:vm-a");
      await page.getByRole("link", { name: /Open ticket/ }).first().waitFor();
      assert.equal(await page.getByRole("heading", { name: "Recent" }).count(), 0);
      await page.close();
    }
  } finally {
    await browser.close();
    server.closeAllConnections();
    server.close();
    rmSync(dist, { recursive: true, force: true });
  }
});
