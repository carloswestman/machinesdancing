// Runs the spike's production build (web/dist-spike) in headless Chromium and prints each run's
// numbers as JSON. Not part of `npm test` or the build, and not a dependency of the app: it needs
// playwright-core and a Chromium, which you bring (see the pull request for what was used):
//   CHROMIUM=/path/to/chromium node spike/measure.mjs [--runs 3] [--repeats N]
// Each run: one renderer, a speed, a window of hours, a scale (tickets).
//
// The real graph page (W4's third part, `npm run build` first, so web/dist) is measured with
//   CHROMIUM=/path/to/chromium node spike/measure.mjs --app [--runs 3] [--tickets 140] [--speed 720] [--seconds 60] [--throttle 4]
// It serves web/dist, opens `/?replay=generated&tickets=N&speed=S&from=13&perf=SECONDS` (the lines
// before 13:00 UTC are applied at once; then the busy hours are played), waits for `window.__perf`
// (src/perf.ts) and prints it. On a Mac with Chrome: CHROMIUM="/Applications/Google Chrome.app/Contents/MacOS/Google Chrome".
import { createServer } from "node:http";
import { readFileSync } from "node:fs";
import { extname, join } from "node:path";
import { chromium } from "playwright-core";

const app = process.argv.includes("--app");
const dist = new URL(app ? "../dist/" : "../dist-spike/", import.meta.url).pathname;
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
const arg = (name, dflt) => (args.includes(name) ? Number(args[args.indexOf(name) + 1]) : dflt);
const runs = arg("--runs", 3);
const scenarios = JSON.parse(process.env.SCENARIOS ?? "null") ?? [
  { speed: 720, from: 14, to: 15, tickets: 70 },
  { speed: 720, from: 14, to: 15, tickets: 70, throttle: 4 },
  { speed: 720, from: 14, to: 15, tickets: 140, throttle: 4 },
  { speed: 720, from: 14, to: 15, tickets: 280, throttle: 4 },
  { speed: 1800, from: 13, to: 16, tickets: 140, throttle: 4 },
];
if (app) {
  const [tickets, speed, seconds, throttle] = [arg("--tickets", 140), arg("--speed", 720), arg("--seconds", 60), arg("--throttle", 1)];
  const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, args: JSON.parse(process.env.CHROMIUM_ARGS ?? "[]"), headless: true });
  for (let i = 0; i < runs; i++) {
    const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
    if (throttle > 1) await (await page.context().newCDPSession(page)).send("Emulation.setCPUThrottlingRate", { rate: throttle });
    await page.goto(`http://127.0.0.1:${port}/?replay=generated&tickets=${tickets}&speed=${speed}&from=13&perf=${seconds}`);
    await page.waitForFunction(() => window.__perf, null, { timeout: (seconds + 120) * 1000, polling: 500 });
    console.log(JSON.stringify({ app: true, tickets, speed, throttle, ...(await page.evaluate(() => window.__perf)) }));
    await page.close();
  }
  await browser.close();
  server.close();
  process.exit(0);
}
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
