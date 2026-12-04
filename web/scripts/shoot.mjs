// Screenshots of the built web app (`npm run build` first, so web/dist), for a VM that can't
// reach the live one:
//   node scripts/shoot.mjs PATH [--widths 1280,390] [--fixture FILE] [--out DIR] [--wait MS] [--viewport-only]
// It serves web/dist, opens PATH (`/tickets`, `/?replay=generated`) at each width and writes
// DIR/<name>-<width>.png (DIR is ./shots by default; the page's full height unless --viewport-only),
// printing each path. `/api/*` is answered from FILE, a JSON object keyed by request
// (scripts/shoot-routes.ts says how), or from the generated day when there is none. The streams are
// left pending (never answered), so the header shows the app as connected. It drives the Chromium in $CHROMIUM (the image sets it) through playwright-core, and
// downloads nothing. The renders are that machine's, with its fonts.
import { createServer } from "node:http";
import { mkdirSync, readFileSync } from "node:fs";
import { extname, join, normalize, resolve } from "node:path";
import { chromium } from "playwright-core";
import { answer, isStream } from "./shoot-routes.ts";

const args = process.argv.slice(2);
const opt = (name, dflt) => (args.includes(name) ? args.splice(args.indexOf(name), 2)[1] : dflt);
const flag = (name) => (args.includes(name) ? args.splice(args.indexOf(name), 1).length > 0 : false);
const widths = opt("--widths", "1280,390").split(",").map(Number);
const fixtureFile = opt("--fixture");
const out = resolve(opt("--out", "shots"));
const wait = Number(opt("--wait", 1500));
const fullPage = !flag("--viewport-only");
const target = args[0];
if (!target?.startsWith("/") || widths.some((w) => !(w > 0))) {
  console.error("usage: node scripts/shoot.mjs PATH [--widths 1280,390] [--fixture FILE] [--out DIR] [--wait MS] [--viewport-only]");
  process.exit(2);
}
if (!process.env.CHROMIUM) {
  console.error("shoot: CHROMIUM is not set (the image sets it to its headless Chromium)");
  process.exit(2);
}
const fixture = fixtureFile ? JSON.parse(readFileSync(fixtureFile, "utf8")) : undefined;

const dist = new URL("../dist/", import.meta.url).pathname;
const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml", ".json": "application/json" };
const server = createServer((req, res) => {
  const url = new URL(req.url, "http://x");
  const a = answer(url.pathname, url.search, fixture);
  if (a) return void res.writeHead(a.status, { "content-type": "application/json" }).end(JSON.stringify(a.body));
  // Anything that isn't a file is the app's page, as the real server does for its routes.
  const p = normalize(url.pathname).replace(/^(\.\.[/\\])+/, "");
  try {
    const body = readFileSync(join(dist, p.endsWith("/") ? "index.html" : p));
    res.writeHead(200, { "content-type": types[extname(p)] ?? "application/octet-stream" }).end(body);
  } catch {
    if (extname(p)) return void res.writeHead(404).end();
    res.writeHead(200, { "content-type": "text/html" }).end(readFileSync(join(dist, "index.html")));
  }
}).listen(0, "127.0.0.1");
await new Promise((r) => server.once("listening", r));
const port = server.address().port;

const name = target.replace(/[^A-Za-z0-9]+/g, "-").replace(/^-|-$/g, "") || "home";
mkdirSync(out, { recursive: true });
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, args: JSON.parse(process.env.CHROMIUM_ARGS ?? "[]"), headless: true });
try {
  for (const w of widths) {
    const page = await browser.newPage({ viewport: { width: w, height: 800 } });
    await page.route("**/api/**", (route) => (isStream(new URL(route.request().url()).pathname) ? undefined : route.fallback()));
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
