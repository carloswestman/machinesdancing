// Runs the spike's production build (web/dist-spike) in headless Chromium and prints each run's
// numbers as JSON. Not part of `npm test` or the build, and not a dependency of the app: it needs
// playwright-core and a Chromium, which you bring (see the pull request for what was used):
//   CHROMIUM=/path/to/chromium node spike/measure.mjs [--runs 3] [--repeats N]
// Each run: one renderer, a speed, a window of hours, a scale (tickets).
import { createServer } from "node:http";
import { readFileSync } from "node:fs";
import { extname, join } from "node:path";
import { chromium } from "playwright-core";

const dist = new URL("../dist-spike/", import.meta.url).pathname;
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

const args = process.argv.slice(2);
const runs = Number(args[args.indexOf("--runs") + 1] || 3);
const scenarios = JSON.parse(process.env.SCENARIOS ?? "null") ?? [
  { speed: 720, from: 14, to: 15, tickets: 70 },
  { speed: 720, from: 14, to: 15, tickets: 70, throttle: 4 },
  { speed: 720, from: 14, to: 15, tickets: 140, throttle: 4 },
  { speed: 720, from: 14, to: 15, tickets: 280, throttle: 4 },
  { speed: 1800, from: 13, to: 16, tickets: 140, throttle: 4 },
];
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, args: JSON.parse(process.env.CHROMIUM_ARGS ?? "[]"), headless: true });
for (const s of scenarios) {
  for (const renderer of ["rf", "canvas"]) {
    for (let i = 0; i < runs; i++) {
      const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
      // A slower machine: the page's main thread runs `throttle` times slower.
      if (s.throttle) await (await page.context().newCDPSession(page)).send("Emulation.setCPUThrottlingRate", { rate: s.throttle });
      await page.goto(`http://127.0.0.1:${port}/?renderer=${renderer}&speed=${s.speed}&from=${s.from}&to=${s.to}&tickets=${s.tickets}`);
      await page.waitForFunction(() => window.__result, null, { timeout: 300_000, polling: 500 });
      console.log(JSON.stringify({ throttle: s.throttle ?? 1, ...(await page.evaluate(() => window.__result)) }));
      await page.close();
    }
  }
}
await browser.close();
server.close();
