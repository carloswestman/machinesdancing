// The Instance tab in a browser, with two made-up instances: each one's tab shows its own
// configuration, and nothing of the other's. Builds the app into a temporary directory and drives
// the Chromium in $CHROMIUM through playwright-core; skipped when there is none.
import test from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createServer, type ServerResponse } from "node:http";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { AddressInfo } from "node:net";
import { chromium } from "playwright-core";
import { serveStatic } from "./shoot-routes.ts";
import { made } from "./instance-fixture.ts";

const web = new URL("..", import.meta.url).pathname;
const NAMES = ["alpha", "beta"];
const SHAS: Record<string, string> = { alpha: "a".repeat(40), beta: "b".repeat(40) };

test("two instances: each one's Instance tab shows its own configuration", { skip: process.env.CHROMIUM ? false : "CHROMIUM is not set", timeout: 180_000 }, async () => {
  const dist = mkdtempSync(join(tmpdir(), "instance-tab-"));
  execFileSync(join(web, "node_modules/.bin/vite"), ["build", "--outDir", dist, "--emptyOutDir"], { cwd: web, stdio: "pipe" });
  const json = (res: ServerResponse, body: unknown, status = 200) => void res.writeHead(status, { "content-type": "application/json" }).end(JSON.stringify(body));
  const asked: string[] = [];
  const server = createServer((req, res) => {
    const url = new URL(req.url ?? "/", "http://x");
    if (url.pathname === "/api/instances") return json(res, { instances: NAMES });
    const m = /^\/api\/i\/([^/]+)\/(.*)$/.exec(url.pathname);
    if (m && NAMES.includes(m[1])) {
      const [, name, rest] = m;
      if (rest === "stream") return void res.writeHead(200, { "content-type": "text/event-stream" }).write(": open\n\n");
      if (rest === "instance") {
        asked.push(name);
        const info = made(name, SHAS[name]);
        // The two differ in more than names: beta's worker may reach one more site.
        if (name === "beta") info.roles.worker.allow.push({ rule: "static.crates.io:443", name: "static.crates.io", ports: "443", credential: null });
        return json(res, info);
      }
      if (rest.startsWith("tickets")) return json(res, { tickets: [{ ticket: "t1", state: "in-flight", agents: [{ role: "worker", vm: `vm-${name}`, status: "active" }] }], slots: { max: 2, used: 1 }, queue: [], work: `https://github.com/example/${name}-work` });
      if (rest.startsWith("egress")) return json(res, { since: 0, until: 1, bucket: 1, buckets: 1, endpoints: [{ key: "api.anthropic.com", ports: [443], conn: [3], refused: [name === "alpha" ? 7 : 0], bytes: null, last: 0, before: false, reason: "", agents: [`vm-${name}`] }] });
      if (rest === "types") return json(res, { types: {} });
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
    const page = await browser.newPage({ viewport: { width: 1280, height: 900 } });
    for (const name of NAMES) {
      const other = NAMES.find((n) => n !== name)!;
      await page.goto(`${base}/i/${name}/`, { waitUntil: "domcontentloaded" });
      await page.getByRole("link", { name: "Instance", exact: true }).click();
      await page.waitForURL(`${base}/i/${name}/instance`);
      await page.getByRole("heading", { name, exact: true }).waitFor();
      const text = await page.evaluate(() => document.body.innerText);
      assert.ok(text.includes(`${name}-worker`) && text.includes(`example/${name}-app`), text);
      assert.ok(text.includes(`running ${SHAS[name].slice(0, 7)}`), text);
      assert.ok(!text.includes(`${other}-worker`) && !text.includes(`${other}-app`) && !text.includes(SHAS[other].slice(0, 7)), "nothing of the other instance");
      assert.equal(text.includes("static.crates.io"), name === "beta");
      assert.equal(text.includes("refused 7 in 24h"), name === "alpha");
      const tree = await page.getByRole("link", { name: SHAS[name].slice(0, 7) }).getAttribute("href");
      assert.equal(tree, `https://github.com/example/${name}-instance/tree/${SHAS[name]}`);
      // The instructions are closed until opened, and <script> in them is text.
      const details = page.locator("details").first();
      assert.equal(await details.evaluate((d) => (d as HTMLDetailsElement).open), false);
      await details.locator("summary").click();
      assert.ok((await details.locator("pre").innerText()).includes("<script>window.pwned = 1</script>"));
      assert.equal(await page.evaluate(() => (window as unknown as { pwned?: number }).pwned), undefined);
    }
    // The picker switches the tab to the other instance's.
    await page.getByRole("combobox", { name: "Instance" }).selectOption("alpha");
    await page.waitForURL(`${base}/i/alpha/instance`);
    await page.getByText("alpha-worker").first().waitFor();
    assert.ok(!(await page.evaluate(() => document.body.innerText)).includes("beta-worker"));
    assert.deepEqual([...new Set(asked)].sort(), NAMES);
  } finally {
    await browser.close();
    server.closeAllConnections();
    server.close();
    rmSync(dist, { recursive: true, force: true });
  }
});
