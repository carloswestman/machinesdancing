// A browser check of an instance whose roles aren't ours: `builder` delivers a pull request and
// `coordinator` delivers messages. Made-up data, answered here (no server): run `npm run build`, then
//   node scripts/e2e-roles.mjs
// It checks that the Lead tab starts the coordinator, the graph tags it, and New ticket works for builder.
import { createServer } from "node:http";
import assert from "node:assert/strict";
import { chromium } from "playwright-core";
import { isStream, serveStatic } from "./shoot-routes.ts";

const dist = new URL("../dist/", import.meta.url).pathname;
const choices = { roles: [{ role: "builder", repos: ["o/r"], delivers: "pull-request" }, { role: "coordinator", repos: ["o/r"], delivers: "messages" }] };
const tickets = [];
const written = [];
const agent = { role: "coordinator", vm: "c0ffee01", status: "active", turns: 1, tokens: 100, in_turn: false, budget: { turns: 60, tokens: 1e6 }, waiting_for_answer: null };
const json = (res, status, body) => res.writeHead(status, { "content-type": "application/json" }).end(JSON.stringify(body));

const server = createServer((req, res) => {
  const url = new URL(req.url, "http://x");
  const p = url.pathname.replace(/^\/api\/i\/[^/]+\//, "/api/");
  if (isStream(url.pathname)) return void res.writeHead(200, { "content-type": "text/event-stream" }).write(": open\n\n");
  if (p === "/api/instances") return json(res, 200, { instances: ["main"] });
  if (p === "/api/session") return json(res, 200, { token: "t" });
  if (p === "/api/tickets" && req.method === "POST") {
    let b = "";
    req.on("data", (c) => (b += c));
    return void req.on("end", () => {
      const t = JSON.parse(b);
      written.push(t);
      tickets.push({ ticket: t.id, title: t.title, state: t.role === "coordinator" ? "in-flight" : t.state, role: t.role ?? "builder", agents: t.role === "coordinator" ? [agent] : [] });
      json(res, 200, { ticket: t.id });
    });
  }
  if (p === "/api/tickets") return json(res, 200, { tickets, choices, slots: { max: 2, used: tickets.length } });
  if (p.startsWith("/api/")) return json(res, 200, { lines: [], messages: [] });
  const f = serveStatic(dist, url.pathname);
  res.writeHead(f.status, f.type ? { "content-type": f.type } : {}).end(f.body);
}).listen(0, "127.0.0.1");
await new Promise((r) => server.once("listening", r));
const base = `http://127.0.0.1:${server.address().port}`;

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, args: JSON.parse(process.env.CHROMIUM_ARGS ?? "[]"), headless: true });
try {
  const page = await browser.newPage({ viewport: { width: 1280, height: 900 } });
  await page.goto(`${base}/i/main/lead`);
  // The Lead tab is there, and starts the coordinator.
  await page.getByRole("link", { name: "Lead", exact: true }).waitFor();
  await page.getByLabel("What do you want to work on?").fill("Plan the next release");
  await page.getByRole("button", { name: "Start" }).click();
  await page.getByText("Write to the lead").first().waitFor();
  assert.equal(written[0].role, "coordinator");
  assert.match(written[0].id, /^coordinator-/);
  // The graph tags it with its own role's name.
  await page.goto(`${base}/i/main/`);
  await page.getByText("coordinator", { exact: true }).first().waitFor();
  assert.ok(await page.locator(".chip", { hasText: /^coordinator$/ }).count() > 0, "the graph's list tags the coordinator");
  // New ticket works for builder.
  await page.goto(`${base}/i/main/tickets`);
  await page.getByRole("button", { name: "New ticket" }).click();
  await page.getByLabel("Title", { exact: true }).fill("Fix it");
  await page.getByRole("button", { name: "Queue", exact: true }).click();
  await page.getByRole("button", { name: "Queue it" }).click();
  await page.waitForTimeout(500);
  const w = written.find((t) => t.title === "Fix it");
  assert.ok(w, "the ticket was written");
  assert.ok(!w.role || w.role === "builder", `written for builder, not ${w.role}`);
  console.log("ok: lead started coordinator; graph tagged it; New ticket wrote", JSON.stringify(w));
} finally {
  await browser.close();
  server.close();
}
