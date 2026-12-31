// An instance whose roles aren't ours, in a browser, with made-up data: `builder` delivers a pull
// request, `coordinator` and `planner` deliver messages. New conversation offers each and starts
// the coordinator, the graph tags it with its own role's name, and New ticket writes for builder.
// Builds the app into a temporary directory and drives the Chromium in $CHROMIUM through
// playwright-core; skipped when there is none.
import test from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createServer, type ServerResponse } from "node:http";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { AddressInfo } from "node:net";
import { chromium } from "playwright-core";
import { isStream, serveStatic } from "./shoot-routes.ts";

const web = new URL("..", import.meta.url).pathname;

test("roles named builder, coordinator and planner: New conversation, graph tag, New ticket", { skip: process.env.CHROMIUM ? false : "CHROMIUM is not set", timeout: 240_000 }, async () => {
  const dist = mkdtempSync(join(tmpdir(), "e2e-roles-"));
  execFileSync(join(web, "node_modules/.bin/vite"), ["build", "--outDir", dist, "--emptyOutDir"], { cwd: web, stdio: "pipe" });
  const choices = {
    roles: [
      { role: "builder", repos: ["o/r"], delivers: "pull-request" },
      { role: "coordinator", repos: ["o/r"], delivers: "messages" },
      { role: "planner", repos: ["o/r"], delivers: "messages" },
    ],
  };
  const tickets: Record<string, unknown>[] = [];
  const written: Record<string, string>[] = [];
  const agent = { role: "coordinator", vm: "c0ffee01", status: "active", turns: 1, tokens: 100, in_turn: false, budget: { turns: 60, tokens: 1e6 }, waiting_for_answer: null };
  const json = (res: ServerResponse, body: unknown, status = 200) => void res.writeHead(status, { "content-type": "application/json" }).end(JSON.stringify(body));
  const server = createServer((req, res) => {
    const url = new URL(req.url ?? "/", "http://x");
    const p = url.pathname.replace(/^\/api\/i\/[^/]+\//, "/api/");
    if (isStream(url.pathname)) return void res.writeHead(200, { "content-type": "text/event-stream" }).write(": open\n\n");
    if (p === "/api/instances") return json(res, { instances: ["main"] });
    if (p === "/api/session") return json(res, { token: "t" });
    if (p === "/api/tickets" && req.method === "POST") {
      let b = "";
      req.on("data", (c) => (b += c));
      return void req.on("end", () => {
        const t = JSON.parse(b);
        written.push(t);
        const lead = t.role === "coordinator";
        tickets.push({ ticket: t.id, title: t.title, state: lead ? "in-flight" : t.state, role: t.role ?? "builder", agents: lead ? [agent] : [] });
        json(res, { ticket: t.id });
      });
    }
    if (p === "/api/tickets") return json(res, { tickets, choices, slots: { max: 2, used: tickets.length } });
    if (p.startsWith("/api/")) return json(res, { lines: [], messages: [] });
    const f = serveStatic(dist, url.pathname);
    res.writeHead(f.status, f.type ? { "content-type": f.type } : {}).end(f.body);
  }).listen(0, "127.0.0.1");
  await new Promise((r) => server.once("listening", r));
  const base = `http://127.0.0.1:${(server.address() as AddressInfo).port}/i/main`;
  const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, args: JSON.parse(process.env.CHROMIUM_ARGS ?? "[]"), headless: true });
  try {
    const page = await browser.newPage({ viewport: { width: 1280, height: 900 } });
    // The Lead tab's address is the console's.
    await page.goto(`${base}/lead`);
    await page.getByRole("link", { name: "Messages", exact: true }).waitFor();
    await page.waitForURL(/\/i\/main\/messages$/);
    // New conversation asks which of the messages roles, and starts the one chosen.
    await page.getByRole("button", { name: "New conversation" }).first().click();
    await page.getByLabel("Role").selectOption("planner");
    await page.getByRole("form", { name: "Start the planner" }).waitFor();
    await page.getByLabel("Role").selectOption("coordinator");
    await page.getByLabel("coordinator: what do you want to work on?").fill("Plan the next release");
    await page.getByRole("form", { name: "Start the coordinator" }).getByRole("button", { name: "Start" }).click();
    await page.getByLabel("Ask or tell the agent").waitFor();
    assert.equal(written[0].role, "coordinator");
    assert.match(written[0].id, /^coordinator-/);
    assert.match(page.url(), /\/messages\/coordinator-/);
    // The graph tags the coordinator with its own role's name.
    await page.goto(`${base}/`);
    await page.locator(".chip", { hasText: /^coordinator$/ }).first().waitFor();
    // New ticket works for builder.
    await page.goto(`${base}/tickets`);
    await page.getByRole("button", { name: "New ticket" }).click();
    await page.getByLabel("Title", { exact: true }).fill("Fix it");
    await page.getByRole("button", { name: "Queue", exact: true }).click();
    await page.getByRole("button", { name: "Queue it" }).click();
    await page.waitForFunction(() => document.body.innerText.length > 0);
    for (let i = 0; i < 20 && !written.some((t) => t.title === "Fix it"); i++) await page.waitForTimeout(100);
    const w = written.find((t) => t.title === "Fix it");
    assert.ok(w, "the ticket was written");
    assert.ok(!w.role || w.role === "builder", `written for builder, not ${w.role}`);
  } finally {
    await browser.close();
    server.close();
    rmSync(dist, { recursive: true, force: true });
  }
});
