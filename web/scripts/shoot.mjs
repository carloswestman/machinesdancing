// Screenshots of the built web app (`npm run build` first, so web/dist), for a VM that can't
// reach the live one:
//   node scripts/shoot.mjs PATH [--widths 1280,390] [--fixture FILE] [--out DIR] [--wait MS] [--viewport-only]
// It serves web/dist, opens PATH (`/tickets`, `/?replay=generated`) at each width and writes
// DIR/<name>-<width>.png (DIR is ./shots by default; the page's full height unless --viewport-only),
// printing each path. `/api/*` is answered from FILE, a JSON object keyed by request
// (scripts/shoot-routes.ts says how), or from the generated day when there is none. The streams are
// answered and left open with nothing on them, so the header shows the app as connected. It drives the Chromium in $CHROMIUM (the image sets it) through playwright-core, and
// downloads nothing. The renders are that machine's, with its fonts.
import { createServer } from "node:http";
import { mkdirSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { chromium } from "playwright-core";
import { answer, isStream, parseArgs, serveStatic } from "./shoot-routes.ts";

let opts;
try {
  opts = parseArgs(process.argv.slice(2));
} catch (e) {
  console.error(e.message);
  process.exit(2);
}
const { target, widths, fixtureFile, wait, fullPage } = opts;
const out = resolve(opts.out);
if (!process.env.CHROMIUM) {
  console.error("shoot: CHROMIUM is not set (the image sets it to its headless Chromium)");
  process.exit(2);
}
const fixture = fixtureFile ? JSON.parse(readFileSync(fixtureFile, "utf8")) : undefined;

const dist = new URL("../dist/", import.meta.url).pathname;
const server = createServer((req, res) => {
  const url = new URL(req.url, "http://x");
  // The streams: open and quiet, so the header shows the app as connected.
  if (isStream(url.pathname)) return void res.writeHead(200, { "content-type": "text/event-stream", "cache-control": "no-store" }).write(": open\n\n");
  const a = answer(url.pathname, url.search, fixture);
  if (a) return void res.writeHead(a.status, { "content-type": "application/json" }).end(JSON.stringify(a.body));
  const f = serveStatic(dist, url.pathname);
  res.writeHead(f.status, f.type ? { "content-type": f.type } : {}).end(f.body);
}).listen(0, "127.0.0.1");
await new Promise((r) => server.once("listening", r));
const port = server.address().port;

const name = target.replace(/[^A-Za-z0-9]+/g, "-").replace(/^-|-$/g, "") || "home";
mkdirSync(out, { recursive: true });
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, args: JSON.parse(process.env.CHROMIUM_ARGS ?? "[]"), headless: true });
try {
  for (const w of widths) {
    const page = await browser.newPage({ viewport: { width: w, height: 800 } });
    await page.goto(`http://127.0.0.1:${port}${target}`, { waitUntil: "load" });
    await page.waitForTimeout(wait);
    const file = join(out, `${name}-${w}.png`);
    await page.screenshot({ path: file, fullPage });
    console.log(file);
    await page.close();
  }
} finally {
  await browser.close();
  server.close();
}
