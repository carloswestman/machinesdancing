// Runs the spike's production build (web/dist-spike) in headless Chromium and prints each run's
// numbers as JSON. Not part of `npm test` or the build, and not a dependency of the app: it needs
// playwright-core (`npm ci`) and a Chromium: in a VM from the image it is $CHROMIUM already; elsewhere you bring one (see the pull request for what was used):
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

// Seeking on the time bar (W4's fifth part) is measured with
//   CHROMIUM=/path/to/chromium node spike/measure.mjs --seek [--runs 3] [--tickets 140] [--throttle 4]
// It serves web/dist, answers `/api/history?day=` with the generated day moved to that day (and the
// streams with nothing), opens the page, and drags the bar back and forth across the last 24 hours
// (a pointer move every 16 ms), then jumps with the keyboard, while counting frame intervals. It
// prints the frames, the p95, the p99, the longest, the dropped (as W4's other numbers) and long tasks.
// Whether the page holds still is measured with
//   CHROMIUM=/path/to/chromium node spike/measure.mjs --steady [--seconds 40] [--tickets 140] [--scenario NAME] [--widths 1280,400]
// `--scenario` takes a substring of a scenario's name (e.g. `--scenario 14400`) and runs only those that
// match (exit 2, listing the names, when none do); `--widths` is a comma list, default `1280,400`.
// It plays a day three ways (`?replay=generated&tickets=140&speed=720&from=13`; `?replay=2026-11-29&speed=600`
// with `/api/history` answered by the generated day moved to that day; and the time bar playing that day
// at 600×), reads the rectangles of the graph's frame, the time bar and the side panel
// (the elements marked `data-steady`) on every frame, and prints how many different ones it saw of each.
// `--app --camera` is the frame-rate run with the camera panning and zooming all through it (drag, Ctrl + wheel, keys).
const app = process.argv.includes("--app");
const steady = process.argv.includes("--steady");
const camera = process.argv.includes("--camera");
const seek = process.argv.includes("--seek");
const dist = new URL(app || seek || steady ? "../dist/" : "../dist-spike/", import.meta.url).pathname;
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
if (steady) {
  const { generateDay } = await import("../scripts/generate-day.ts");
  const [tickets, seconds] = [arg("--tickets", 140), arg("--seconds", 40)];
  const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, args: JSON.parse(process.env.CHROMIUM_ARGS ?? "[]"), headless: true });
  const all = [
    { name: "generated, 720×", url: `/?replay=generated&tickets=${tickets}&speed=720&from=13`, history: false },
    { name: "2026-11-29, 600×", url: "/?replay=2026-11-29&speed=600", history: true },
    { name: "time bar playing yesterday, 600×", url: "/", history: true, bar: true, barSpeed: 600 },
    { name: "time bar playing yesterday, 14400×", url: "/", history: true, bar: true, barSpeed: 14400 },
  ];
  const want = args.includes("--scenario") ? args[args.indexOf("--scenario") + 1] : "";
  const scenarios = all.filter((s) => s.name.includes(want));
  if (!scenarios.length) {
    console.error(`no scenario matches "${want}"; the names are:\n${all.map((s) => "  " + s.name).join("\n")}`);
    process.exit(2);
  }
  const widths = (args.includes("--widths") ? args[args.indexOf("--widths") + 1] : "1280,400").split(",").map((w) => [Number(w), 800]);
  for (const sc of scenarios) {
    for (const [w, h] of widths) {
      const page = await browser.newPage({ viewport: { width: w, height: h } });
      await page.route(/\/api\/(i\/[^/]+\/)?history\?/, (route) => {
        const day = new URL(route.request().url()).searchParams.get("day");
        const lines = generateDay({ tickets, day });
        route.fulfill({ json: { day, truncated: false, cap: 50000, count: lines.length, lines: lines.filter((l) => l.source !== "barre"), barre: { available: true, since: null, lines: lines.filter((l) => l.source === "barre") } } });
      });
      await page.route("**/api/instances", (route) => route.fulfill({ json: { instances: ["demo"] } }));
      await page.route(/\/api\/(i\/[^/]+\/)?stream/, (route) => (sc.history && !sc.bar ? route.abort() : route.abort()));
      await page.goto(`http://127.0.0.1:${port}${sc.url}`);
      if (w < 1024) await page.getByRole("button", { name: /Show the drawing/ }).click();
      await page.waitForSelector('[data-steady="frame"]');
      if (sc.bar) {
        await page.waitForSelector('[data-steady="timebar"]');
        await page.waitForTimeout(2000);
        await page.getByRole("button", { name: "Previous day" }).click();
        await page.waitForTimeout(1500);
        const box = await page.getByRole("slider").boundingBox();
        await page.mouse.click(box.x + box.width * 0.55, box.y + box.height / 2);
        await page.getByRole("button", { name: /^Speed/ }).click();
        await page.getByRole("menuitemradio", { name: new RegExp(`^${sc.barSpeed}×`) }).click();
      }
      await page.waitForTimeout(1500);
      await page.evaluate(() => {
        window.__rects = {};
        const names = ["frame", "timebar", "panel"];
        const loop = () => {
          for (const n of names) {
            const el = document.querySelector(`[data-steady="${n}"]`);
            const r = el ? el.getBoundingClientRect() : null;
            const k = r ? [r.x, r.y + scrollY, r.width, r.height].map((v) => Math.round(v * 100) / 100).join(",") : "absent";
            (window.__rects[n] ??= {})[k] = (window.__rects[n][k] ?? 0) + 1;
          }
          window.__frames = (window.__frames ?? 0) + 1;
          requestAnimationFrame(loop);
        };
        requestAnimationFrame(loop);
        window.__agents = () => document.querySelector("[aria-labelledby=list-h] p")?.textContent;
      });
      const a0 = await page.evaluate(() => window.__agents());
      await page.waitForTimeout(seconds * 1000);
      const r = await page.evaluate(() => ({ rects: window.__rects, frames: window.__frames, agents: window.__agents() }));
      const out = {};
      for (const [n, v] of Object.entries(r.rects)) out[n] = Object.keys(v).length === 1 ? { steady: true, rect: Object.keys(v)[0] } : { steady: false, distinct: v };
      console.log(JSON.stringify({ steady: true, scenario: sc.name, viewport: `${w}x${h}`, frames: r.frames, agentsAtStart: a0, agentsAtEnd: r.agents, ...out }));
      await page.close();
    }
  }
  await browser.close();
  server.close();
  process.exit(0);
}
if (seek) {
  const { generateDay, DEFAULT_DAY } = await import("../scripts/generate-day.ts");
  const [tickets, throttle] = [arg("--tickets", 140), arg("--throttle", 1)];
  const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, args: JSON.parse(process.env.CHROMIUM_ARGS ?? "[]"), headless: true });
  for (let i = 0; i < runs; i++) {
    const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
    if (throttle > 1) await (await page.context().newCDPSession(page)).send("Emulation.setCPUThrottlingRate", { rate: throttle });
    await page.route(/\/api\/(i\/[^/]+\/)?history\?/, (route) => {
      const day = new URL(route.request().url()).searchParams.get("day");
      const shift = Date.parse(`${day}T00:00:00Z`) - Date.parse(`${DEFAULT_DAY}T00:00:00Z`);
      const lines = generateDay({ tickets }).map((l) => ({ ...l, event: { ...l.event, at: new Date(Date.parse(String(l.event.at)) + shift).toISOString() } }));
      route.fulfill({ json: { day, truncated: false, cap: 50000, count: lines.length, lines: lines.filter((l) => l.source !== "barre"), barre: { available: true, since: null, lines: lines.filter((l) => l.source === "barre") } } });
    });
    await page.route("**/api/instances", (route) => route.fulfill({ json: { instances: ["demo"] } }));
    await page.route(/\/api\/(i\/[^/]+\/)?stream/, (route) => route.abort());
    await page.goto(`http://127.0.0.1:${port}/`);
    const bar = page.getByRole("slider");
    await bar.waitFor();
    await page.waitForTimeout(3000); // the marks' days are fetched after the first paint
    await page.evaluate(() => {
      window.__frames = [];
      let last = 0;
      const loop = (t) => {
        if (last) window.__frames.push(t - last);
        last = t;
        requestAnimationFrame(loop);
      };
      requestAnimationFrame(loop);
      window.__long = 0;
      new PerformanceObserver((l) => (window.__long += l.getEntries().filter((e) => e.duration > 50).length)).observe({ entryTypes: ["longtask"] });
    });
    const box = await bar.boundingBox();
    const y = box.y + box.height / 2;
    const at = (f) => box.x + box.width * f;
    for (let pass = 0; pass < 3; pass++) {
      await page.mouse.move(at(0.9), y);
      await page.mouse.down();
      for (let k = 0; k <= 60; k++) {
        await page.mouse.move(at(0.9 - (0.8 * k) / 60), y);
        await page.waitForTimeout(16);
      }
      await page.mouse.up();
      await page.waitForTimeout(500);
      await bar.press("Home");
      await page.waitForTimeout(500);
      await bar.press("PageUp");
      await bar.press("ArrowLeft");
      await page.waitForTimeout(500);
    }
    const r = await page.evaluate(() => ({ frames: window.__frames, long: window.__long }));
    const d = [...r.frames].sort((a, b) => a - b);
    const pct = (p) => d[Math.min(d.length - 1, Math.floor(p * d.length))] ?? 0;
    const frame = 1000 / 60;
    const dropped = r.frames.reduce((n, x) => n + (x > 1.5 * frame ? Math.round(x / frame) - 1 : 0), 0);
    console.log(JSON.stringify({ seek: true, tickets, throttle, frames: d.length, frameMsP95: +pct(0.95).toFixed(1), frameMsP99: +pct(0.99).toFixed(1), frameMsMax: +(d.at(-1) ?? 0).toFixed(1), dropped, droppedPct: +((100 * dropped) / Math.max(1, d.length + dropped)).toFixed(1), longTasks: r.long }));
    await page.close();
  }
  await browser.close();
  server.close();
  process.exit(0);
}
if (app) {
  const [tickets, speed, seconds, throttle] = [arg("--tickets", 140), arg("--speed", 720), arg("--seconds", 60), arg("--throttle", 1)];
  const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, args: JSON.parse(process.env.CHROMIUM_ARGS ?? "[]"), headless: true });
  for (let i = 0; i < runs; i++) {
    const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
    if (throttle > 1) await (await page.context().newCDPSession(page)).send("Emulation.setCPUThrottlingRate", { rate: throttle });
    await page.goto(`http://127.0.0.1:${port}/?replay=generated&tickets=${tickets}&speed=${speed}&from=13&perf=${seconds}`);
    // With --camera the camera pans and zooms all through the run: drags, Ctrl + wheel at the pointer, the keys.
    let moving = true;
    const drive = !camera ? Promise.resolve() : (async () => {
      const frame = page.locator('[data-steady="frame"]');
      await frame.waitFor();
      const b = await frame.boundingBox();
      const [cx, cy] = [b.x + b.width / 2, b.y + b.height / 2];
      await page.mouse.move(cx, cy);
      for (let i = 0; moving; i++) {
        const dx = (i % 2 ? -1 : 1) * 160;
        await page.mouse.down();
        for (let k = 1; k <= 20; k++) {
          await page.mouse.move(cx + (dx * k) / 20, cy + (i % 3 ? 1 : -1) * 3 * k);
          await page.waitForTimeout(16);
        }
        await page.mouse.up();
        await page.keyboard.down("Control");
        for (let k = 0; k < 12; k++) {
          await page.mouse.wheel(0, i % 2 ? 90 : -90);
          await page.waitForTimeout(16);
        }
        await page.keyboard.up("Control");
        await page.locator("canvas").first().focus();
        await page.keyboard.press("Shift+ArrowDown");
        await page.keyboard.press(i % 4 === 3 ? "0" : "+");
      }
    })();
    // How long the drawing was at each quality (full, lite, flat), sampled twice a second.
    const quality = {};
    const sampler = setInterval(async () => {
      const q = await page.getAttribute('[data-steady="frame"]', "data-quality").catch(() => null);
      if (q) quality[q] = (quality[q] ?? 0) + 1;
    }, 500);
    await page.waitForFunction(() => window.__perf, null, { timeout: (seconds + 120) * 1000, polling: 500 });
    clearInterval(sampler);
    moving = false;
    await drive;
    console.log(JSON.stringify({ app: true, camera: camera ? "moving" : "still", quality, tickets, speed, throttle, ...(await page.evaluate(() => window.__perf)) }));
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
