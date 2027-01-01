// Going back in time on the time bar, then Go live, must leave everything where it was: the nav at the same y
// (fresh load, in the past, and after Go live), at 1280 and 390 wide, and the header's status pill (live / not live)
// must not move. Needs `npm run build` first, playwright-core and a Chromium ($CHROMIUM):
//   node spike/nav-steady.mjs        (prints JSON per width; exits 1 if anything moved or overlaps)
import { createServer } from "node:http";
import { readFileSync } from "node:fs";
import { extname, join } from "node:path";
import { chromium } from "playwright-core";

const { generateDay } = await import("../scripts/generate-day.ts");
const dist = new URL("../dist/", import.meta.url).pathname;
const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css" };
const server = createServer((req, res) => {
  const p = new URL(req.url, "http://x").pathname.replace(/^\/$/, "/index.html");
  try {
    const body = readFileSync(join(dist, p));
    res.writeHead(200, { "content-type": types[extname(p)] ?? "application/octet-stream" }).end(body);
  } catch {
    res.writeHead(404).end();
  }
}).listen(0);
const port = server.address().port;
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, args: JSON.parse(process.env.CHROMIUM_ARGS ?? "[]"), headless: true });
let bad = false;
for (const [w, h] of [[1280, 800], [390, 800]]) {
  const page = await browser.newPage({ viewport: { width: w, height: h } });
  await page.route(/\/api\/(i\/[^/]+\/)?history\?/, (route) => {
    const day = new URL(route.request().url()).searchParams.get("day");
    const lines = generateDay({ tickets: 40, day });
    route.fulfill({ json: { day, truncated: false, cap: 50000, count: lines.length, lines: lines.filter((l) => l.source !== "barre"), barre: { available: true, since: "2026-11-30T04:16:41.183562547Z", lines: lines.filter((l) => l.source === "barre") } } });
  });
  await page.route("**/api/instances", (route) => route.fulfill({ json: { instances: ["demo"] } }));
  await page.route(/\/api\/(i\/[^/]+\/)?stream/, (route) => route.abort());
  await page.goto(`http://127.0.0.1:${port}/${process.env.DBG ? "?dbg" : ""}`);
  if (w < 1024) await page.getByRole("button", { name: /Show the drawing/ }).click();
  await page.waitForSelector('[data-steady="timebar"]');
  await page.waitForTimeout(2500);
  const state = () =>
    page.evaluate(() => {
      const nav = document.querySelector('nav[aria-label="Pages"]').getBoundingClientRect().y + scrollY;
      const hd = [...document.querySelectorAll("header, header *")].map((e) => e.tagName + e.getBoundingClientRect().height.toFixed(1)).join(" ");
      const top = document.querySelector('[data-steady="graph"], canvas')?.getBoundingClientRect().y;
      const tbh = document.querySelector('[data-steady="timebar"]').getBoundingClientRect().height;
      const el = [...document.querySelectorAll("h2, h3, summary")].find((e) => e.textContent.trim().startsWith("The graph as a list"));
      const next = el ? Math.round((el.getBoundingClientRect().y + scrollY) * 100) / 100 : null;
      return { next, top: top === undefined ? null : Math.round((top + scrollY) * 100) / 100, tbh: Math.round(tbh * 100) / 100, hd: location.search.includes("dbg") ? hd : undefined, nav: Math.round(nav * 100) / 100, pill: document.querySelector('[aria-label="Connections"] button[aria-label="Go live"]') ? "not live" : "live", pillY: Math.round((document.querySelector('[aria-label="Connections"]').getBoundingClientRect().y + scrollY) * 100) / 100 };
    });
  const before = await state();
  await page.getByRole("slider").scrollIntoViewIfNeeded();
  const box = await page.getByRole("slider").boundingBox();
  await page.mouse.click(box.x + box.width * 0.4, box.y + box.height / 2);
  await page.waitForTimeout(1500);
  const past = await state();
  if (process.env.DBG) { console.error(await page.getByRole("slider").getAttribute("aria-valuetext"), JSON.stringify(box)); await page.screenshot({ path: `/tmp/nav-${w}.png` }); }
  await page.evaluate(() => scrollTo(0, 0));
  await page.getByRole("status", { name: "Connections" }).getByRole("button", { name: "Go live" }).click();
  await page.waitForTimeout(1500);
  const after = await state();
  const ok = before.nav === past.nav && past.nav === after.nav && before.next === past.next && past.next === after.next && past.pill === "not live" && before.pill === "live" && after.pill === "live" && before.pillY === past.pillY && past.pillY === after.pillY && before.next !== null && before.top !== null && before.top === past.top && past.top === after.top && before.tbh === past.tbh;
  bad ||= !ok;
  console.log(JSON.stringify({ ok, viewport: `${w}x${h}`, before, past, after }));
  await page.close();
}
await browser.close();
server.close();
process.exit(bad ? 1 : 0);
