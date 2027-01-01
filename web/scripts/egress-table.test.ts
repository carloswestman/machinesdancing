// The egress panel in a browser, with made-up lines: the rows, their order, opening a row, the window.
// Builds the app into a temporary directory and drives the Chromium in $CHROMIUM through
// playwright-core; skipped when there is none.
import test from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createServer } from "node:http";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { AddressInfo } from "node:net";
import { chromium, type Page } from "playwright-core";
import { INSTANCE, serveStatic, unprefixed } from "./shoot-routes.ts";
import { madeUpLines, streamLine } from "./egress-lines.ts";

const web = new URL("..", import.meta.url).pathname;
const fixture = JSON.parse(readFileSync(new URL("./readme-fixture.json", import.meta.url), "utf8")) as Record<string, unknown>;

/** Sparklines on screen: the ones with a size (the phone's and the wide one's are each hidden at the other width). */
const visibleSparks = (page: Page) => page.locator('table[aria-label="Endpoints"] svg[role="img"]').evaluateAll((s) => s.filter((e) => e.getBoundingClientRect().width > 0).length);

/** The header's line is the sum of the rows' cells: one source. Only when all the rows are shown. */
async function headerMatchesTable(page: Page) {
  const head = (await page.getByText(/ connections · /).first().innerText()).match(/^(\d+) connections · (\d+) refused/)!;
  const open = await page.getByRole("button", { name: /^Show top 5/ }).count();
  if (!open) return;
  const sums = await page.locator('table[aria-label="Endpoints"] tbody > tr:not(:has(td[colspan]))').evaluateAll((trs) => {
    const heads = [...document.querySelectorAll('table[aria-label="Endpoints"] thead th')].filter((h) => (h as HTMLElement).offsetParent !== null).map((h) => h.textContent ?? "");
    const ci = heads.findIndex((h) => h.startsWith("Connections"));
    const ri = heads.findIndex((h) => h.startsWith("Refused"));
    let c = 0;
    let r = 0;
    for (const tr of trs) {
      const tds = [...tr.querySelectorAll("td")].filter((d) => (d as HTMLElement).offsetParent !== null);
      c += Number(tds[ci].textContent);
      r += Number(tds[ri].textContent);
    }
    return [c, r];
  });
  assert.deepEqual([Number(head[1]), Number(head[2])], sums, "the header is the table's sums");
}

// A fixed now for the lines and for the page, so the fixture's dates (2026) read the same in any year.
const NOW = Date.UTC(2026, 11, 2, 12);

test("the egress panel: endpoints, their order, a row opened", { skip: process.env.CHROMIUM ? false : "CHROMIUM is not set", timeout: 180_000 }, async () => {
  const dist = mkdtempSync(join(tmpdir(), "egress-table-"));
  execFileSync(join(web, "node_modules/.bin/vite"), ["build", "--outDir", dist, "--emptyOutDir"], { cwd: web, stdio: "pipe" });
  const lines = madeUpLines(NOW);
  const server = createServer((req, res) => {
    const url = new URL(req.url ?? "/", "http://x");
    // The page's routes are its instance's (`/api/i/main/…`); the fixture's and these are without it.
    const path = unprefixed(url.pathname);
    if (path === "/api/instances") return void res.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify({ instances: [INSTANCE] }));
    if (path === "/api/stream") {
      res.writeHead(200, { "content-type": "text/event-stream", "cache-control": "no-store" });
      res.write(": open\n\n");
      // One line of barre's once the agents are known, so that this one has an egress to pick.
      setTimeout(() => {
        const l = streamLine(NOW);
        if (!res.destroyed) res.write(`id: r=;m=;b=stream-1\nevent: barre\ndata: ${JSON.stringify({ source: "barre", id: "stream-1", event: l })}\n\n`);
      }, 1500);
      return;
    }
    if (path === "/api/egress") {
      const vm = url.searchParams.get("vm");
      return void res.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify({ lines: lines.filter((l) => !vm || l.vm === vm) }));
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
    const page: Page = await browser.newPage({ viewport: { width: 1280, height: 900 } });
    await page.clock.setFixedTime(NOW);
    await page.goto(base + "/", { waitUntil: "domcontentloaded" });
    const keys = () => page.locator('table[aria-label="Endpoints"] tbody > tr:not(:has(td[colspan])) button[aria-expanded]').evaluateAll((bs) => bs.map((b) => b.querySelector(".font-mono")!.textContent));
    const until = async (what: string, ok: () => Promise<boolean>) => {
      const end = Date.now() + 10_000;
      while (!(await ok())) {
        assert.ok(Date.now() < end, `timed out: ${what}`);
        await new Promise((r) => setTimeout(r, 100));
      }
    };

    await new Promise((r) => setTimeout(r, 2500));
    // barre's hub: every agent's endpoints, last seen first, with the agents that reached each.
    await page.getByRole("button", { name: "barre (egress)" }).first().click();
    await page.locator('table[aria-label="Endpoints"]').waitFor();
    // At once: the window chips, the totals and five rows with sparklines; nothing to click first.
    assert.equal(await page.getByRole("group", { name: "Window" }).getByRole("button", { pressed: true }).innerText(), "24 h");
    assert.deepEqual(await keys(), ["new.dev", "registry.npmjs.org", "evil.example", "cdn.example.org", "pypi.org"]);
    assert.equal(await visibleSparks(page), 5);
    await page.getByRole("button", { name: "Show all 8 endpoints" }).click();
    assert.deepEqual(await keys(), ["new.dev", "registry.npmjs.org", "evil.example", "cdn.example.org", "pypi.org", "files.pythonhosted.org", "telemetry.example.net", "api.github.com"]);
    assert.equal(await page.locator('table[aria-label="Endpoints"]').count(), 1, "the same table, in place");
    await headerMatchesTable(page);
    const text = await page.locator('table[aria-label="Endpoints"]').innerText();
    assert.match(text, /Agents/);
    assert.equal(await page.getByText("new", { exact: true }).count(), 1, "only new.dev is new");
    const evil = page.locator(`table[aria-label="Endpoints"] tbody tr`, { hasText: "evil.example" }).first();
    assert.match(await evil.innerText(), /refused · name not allowed/);
    assert.equal(await page.locator(`table[aria-label="Endpoints"] tbody tr`, { hasText: "new.dev" }).first().locator("td").nth(2).innerText(), "2", "a line of the stream is counted with the record's");
    assert.equal(await page.locator(`table[aria-label="Endpoints"] tbody tr`, { hasText: "registry.npmjs.org" }).first().locator("td").nth(2).innerText(), "7", "lookups and connections together, in 24 hours");
    assert.ok((await page.locator('svg[role="img"][aria-label*="refused"]').count()) >= 1, "a sparkline says what was refused");

    // At the side panel's width nothing overflows it, and a name breaks only after a dot.
    const fits = async (what: string) => {
      const o = await page.locator('table[aria-label="Endpoints"]').evaluate((t) => {
        const box = t.parentElement!;
        const right = box.getBoundingClientRect().right;
        const cut = [...t.querySelectorAll("th, td, li > span:last-child")].filter((e) => e.getBoundingClientRect().right > right + 0.5).map((e) => e.textContent);
        return { scroll: box.scrollWidth - box.clientWidth, cut };
      });
      assert.deepEqual(o, { scroll: 0, cut: [] }, `${what} fits the panel`);
    };
    await fits("the hub");
    const names = await page.locator("tbody tr button[aria-expanded] .font-mono[title]").evaluateAll((els) =>
      els.map((el) => {
        // The lines a name takes: each ends at a dot or at its end.
        const r = document.createRange();
        const text = el.textContent ?? "";
        const t = [...el.childNodes].filter((n) => n.nodeType === 3);
        const lines: string[] = [];
        let top = -1;
        for (const n of t) for (let i = 0; i < (n.textContent ?? "").length; i++) {
          r.setStart(n, i);
          r.setEnd(n, i + 1);
          const y = Math.round(r.getBoundingClientRect().top);
          if (y !== top) lines.push("");
          top = y;
          lines[lines.length - 1] += n.textContent![i];
        }
        return { text, lines };
      }),
    );
    for (const n of names) for (const l of n.lines.slice(0, -1)) assert.ok(/\.$|^\./.test(l) || n.text.includes(l + "."), `${n.text} broke inside a label: ${n.lines.join(" | ")}`);
    const shot = async (name: string) => void (process.env.EGRESS_SHOTS && (await page.screenshot({ path: join(process.env.EGRESS_SHOTS, `${name}.png`), fullPage: true })));
    await shot("hub");

    // Sorting by a header: volume, then name.
    await page.getByRole("button", { name: "Connections" }).click();
    assert.deepEqual(await keys(), ["registry.npmjs.org", "api.github.com", "cdn.example.org", "evil.example", "files.pythonhosted.org", "new.dev", "pypi.org", "telemetry.example.net"]);
    await page.getByRole("button", { name: "Endpoint" }).click();
    assert.deepEqual((await keys()).slice(0, 4), ["api.github.com", "cdn.example.org", "evil.example", "files.pythonhosted.org"]);
    await page.getByRole("button", { name: "Refused" }).click();
    assert.equal((await keys())[0], "evil.example", "sorting by refused puts them first");

    // The window: the last hour leaves out what was an hour ago and more.
    await page.getByRole("group", { name: "Window" }).getByRole("button", { name: "1 h" }).click();
    await until("the last hour", async () => !(await keys()).includes("api.github.com"));
    assert.deepEqual(await keys(), ["evil.example", "new.dev", "registry.npmjs.org"], "the rows change with the window");
    await headerMatchesTable(page);
    await page.getByRole("group", { name: "Window" }).getByRole("button", { name: "24 h" }).click();
    await until("24 hours", async () => (await keys()).includes("api.github.com"));

    // A row opens to its lines, newest first.
    await page.getByRole("button", { name: "evil.example: open its lines" }).click();
    const items = page.locator('ul[aria-label="Egress"] li');
    assert.equal(await items.count(), 3, "the lines the page has, the older one too");
    assert.match(await items.first().innerText(), /refused/);
    await fits("the hub with a row open");
    await shot("hub-row-open");
    await page.getByRole("button", { name: "evil.example: close its lines" }).click();
    assert.equal(await items.count(), 0);

    // An agent's egress: the same endpoints of that agent alone, with no agents column.
    await page.getByRole("button", { name: /^egress/ }).first().click();
    await until("the agent's egress", async () => (await page.locator("#panel-h").innerText()).startsWith("Egress of"));
    await page.locator('table[aria-label="Endpoints"]').waitFor();
    assert.doesNotMatch(await page.locator('table[aria-label="Endpoints"]').innerText(), /Agents/);
    assert.equal((await keys()).includes("evil.example"), false, "the other agent's refusal isn't here");
    await fits("the agent's egress");
    await shot("agent");

    // On a phone: the same, the sparkline under the name at the width of its cell, names broken at dots only.
    const phone = await browser.newPage({ viewport: { width: 390, height: 844 } });
    await phone.clock.setFixedTime(NOW);
    await phone.goto(base + "/", { waitUntil: "domcontentloaded" });
    await new Promise((r) => setTimeout(r, 2500));
    await phone.getByRole("button", { name: /^egress/ }).first().click();
    await phone.locator('table[aria-label="Endpoints"]').waitFor();
    assert.equal(await phone.locator('table[aria-label="Endpoints"] tbody > tr:not(:has(td[colspan]))').count(), 5);
    assert.equal(await visibleSparks(phone), 5);
    const geo = await phone.locator('table[aria-label="Endpoints"] tbody > tr:not(:has(td[colspan]))').first().evaluate((tr) => {
      const name = tr.querySelector(".font-mono[title]")!.getBoundingClientRect();
      const svg = [...tr.querySelectorAll("svg")].find((s) => s.getBoundingClientRect().width > 0)!.getBoundingClientRect();
      const cell = tr.querySelector("td")!.getBoundingClientRect();
      return { under: svg.top >= name.bottom - 1, full: cell.width - svg.width < 8, wide: svg.width > 80 };
    });
    assert.deepEqual(geo, { under: true, full: true, wide: true });
    await headerMatchesTable(phone);
    const tableOverflow = await phone.locator('table[aria-label="Endpoints"]').evaluate((t) => t.parentElement!.scrollWidth - t.parentElement!.clientWidth);
    assert.equal(tableOverflow, 0, "nothing runs off the panel at 390");
    const before = await phone.getByText(/ connections · /).first().innerText();
    await phone.getByRole("group", { name: "Window" }).getByRole("button", { name: "1 h" }).click();
    await until("the phone's hour", async () => (await phone.getByText(/ connections · /).first().innerText()) !== before);
    await headerMatchesTable(phone);
    await phone.getByRole("group", { name: "Window" }).getByRole("button", { name: "24 h" }).click();
    await phone.getByRole("button", { name: /^Show all \d+ endpoints/ }).click();
    assert.ok((await phone.locator('table[aria-label="Endpoints"] tbody > tr:not(:has(td[colspan]))').count()) > 5);
    await headerMatchesTable(phone);
    if (process.env.EGRESS_SHOTS) await phone.screenshot({ path: join(process.env.EGRESS_SHOTS, "phone.png"), fullPage: true });
  } finally {
    await browser.close();
    server.closeAllConnections();
    server.close();
    rmSync(dist, { recursive: true, force: true });
  }
});
