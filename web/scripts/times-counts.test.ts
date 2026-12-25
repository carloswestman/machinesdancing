// Times and edge counts in a browser, with made-up data: an edge with 11 messages through and one
// refused reads "11 · ✕1" and isn't all red; a summary's last events say "N min ago", the full time in `title`.
// Builds the app into a temporary directory and drives the Chromium in $CHROMIUM; skipped when there is none.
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

test("an edge says passed and refused apart; a summary's times say how long ago", { skip: process.env.CHROMIUM ? false : "CHROMIUM is not set", timeout: 180_000 }, async () => {
  const dist = mkdtempSync(join(tmpdir(), "times-counts-"));
  execFileSync(join(web, "node_modules/.bin/vite"), ["build", "--outDir", dist, "--emptyOutDir"], { cwd: web, stdio: "pipe" });
  const now = Date.now();
  const iso = (ago: number) => new Date(now - ago).toISOString();
  const events = [
    { id: "E1", at: iso(5 * 60_000), event: "agent.spawned", vm: "9b20d5e3", ticket: "dark-mode", role: "worker" },
    { id: "E2", at: iso(2 * 3600_000), event: "ticket.queued", ticket: "dark-mode" },
  ];
  const server = createServer((req, res) => {
    const url = new URL(req.url ?? "/", "http://x");
    const path = unprefixed(url.pathname);
    if (path === "/api/instances") return void res.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify({ instances: [INSTANCE] }));
    if (path === "/api/stream") {
      res.writeHead(200, { "content-type": "text/event-stream", "cache-control": "no-store" });
      res.write(": open\n\n");
      setTimeout(() => {
        for (let i = 0; i < 12; i++) {
          const event = { id: `T${i}`, at: iso(60_000 - i), vm: "9b20d5e3", event: "connect", name: i === 11 ? "evil.example" : "ok.example", port: 443, decision: i === 11 ? "refuse" : "allow", ...(i === 11 ? { reason: "name not allowed" } : {}) };
          if (!res.destroyed) res.write(`id: r=;m=;b=T${i}\nevent: barre\ndata: ${JSON.stringify({ source: "barre", id: `T${i}`, event })}\n\n`);
        }
      }, 1500);
      return;
    }
    if (path === "/api/tickets/dark-mode/events") return void res.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify({ events }));
    if (path === "/api/tickets/dark-mode/messages") {
      const m = { id: "01MAK3Q7ZT0000000000000009", at: iso(5 * 60_000), from: "system", to: "worker:9b20d5e3", type: "task", body: { ticket: "dark-mode", title: "Dark mode", text: "Do it." } };
      return void res.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify({ messages: [m] }));
    }
    if (path.startsWith("/api/")) {
      const key = [path + url.search, path].find((k) => Object.hasOwn(fixture, k));
      return void res.writeHead(key ? 200 : 404, { "content-type": "application/json" }).end(JSON.stringify(key ? fixture[key] : {}));
    }
    const f = serveStatic(dist, url.pathname);
    res.writeHead(f.status, f.type ? { "content-type": f.type } : {}).end(f.body);
  }).listen(0, "127.0.0.1");
  await new Promise((r) => server.once("listening", r));
  const base = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
  const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, args: JSON.parse(process.env.CHROMIUM_ARGS ?? "[]"), headless: true });
  try {
    const page = await browser.newPage({ viewport: { width: 1280, height: 900 } });
    await page.goto(base + "/", { waitUntil: "domcontentloaded" });
    const chip = page.getByRole("button", { name: /^egress 11/ });
    await chip.waitFor({ timeout: 15_000 });
    assert.equal((await chip.innerText()).replace(/\s+/g, " ").trim(), "egress 11 · ✕1");
    // The chip isn't all red: only the refused count is.
    assert.equal(await chip.evaluate((c) => c.classList.contains("text-refused")), false);
    assert.equal(await chip.locator(".text-refused").innerText(), "· ✕1");

    await page.getByRole("button", { name: "dark-mode", exact: true }).first().click();
    const last = page.locator("time", { hasText: "5 min ago" }).first();
    await last.waitFor();
    assert.equal(await last.getAttribute("title"), `${iso(5 * 60_000).slice(0, 19).replace("T", " ")} UTC`);
    assert.equal(await last.getAttribute("datetime"), iso(5 * 60_000));
    // The ticket page: the Conversation and the Timeline tell the recent event the same way.
    await page.goto(base + "/tickets/dark-mode", { waitUntil: "domcontentloaded" });
    const rows = page.getByRole("list", { name: "Timeline" }).locator("time", { hasText: "5 min ago" });
    await rows.first().waitFor({ timeout: 15_000 });
    assert.equal(await rows.first().getAttribute("title"), `${iso(5 * 60_000).slice(0, 19).replace("T", " ")} UTC`);
    const title = `${iso(5 * 60_000).slice(0, 19).replace("T", " ")} UTC`;
    const inConversation = page.locator("time", { hasText: "5 min ago" }).and(page.locator(`[title="${title}"]`));
    assert.ok((await inConversation.count()) >= 2, "the Conversation and the Timeline both say 5 min ago");
    await page.screenshot({ path: process.env.TIMES_COUNTS_SHOT ?? "/tmp/times-counts.png" });
  } finally {
    await browser.close();
    server.close();
  }
});
