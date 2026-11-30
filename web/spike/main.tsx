// The spike: one drawing at a time, fed the generated day through the page's own replay
// (src/replay.ts), with a frame counter beside it. `?renderer=rf|canvas&speed=N&from=14&to=15&tickets=N`.
// The lines before `from` (hours, UTC) are applied at once; the window is played, and measured.

import { createRoot } from "react-dom/client";
import { generateDay } from "../scripts/generate-day.ts";
import { schedule, toSseEvents, type ReplayLine } from "../src/replay.ts";
import { Store, WIDTH, HEIGHT } from "./model.ts";
import { ReactFlowView } from "./ReactFlowView.tsx";
import { CanvasView } from "./CanvasView.tsx";

const q = new URLSearchParams(location.search);
const renderer = q.get("renderer") === "canvas" ? "canvas" : "rf";
const speed = Number(q.get("speed") ?? 360);
const from = Number(q.get("from") ?? 14);
const to = Number(q.get("to") ?? 15);
const tickets = Number(q.get("tickets") ?? 70);

const lines = generateDay({ tickets }) as ReplayLine[];
const day = Date.parse("2026-01-15T00:00:00Z");
const at = (l: ReplayLine) => Date.parse(String(l.event.at));
const before = lines.filter((l) => at(l) < day + from * 3600_000);
const inWindow = lines.filter((l) => at(l) >= day + from * 3600_000 && at(l) < day + to * 3600_000);

const store = new Store();
const now = performance.now();
for (const l of before) store.apply(l, now, true);

createRoot(document.getElementById("root")!).render(
  <div style={{ width: WIDTH, height: HEIGHT, position: "relative" }}>{renderer === "rf" ? <ReactFlowView store={store} /> : <CanvasView store={store} />}</div>,
);

interface Result {
  renderer: string;
  speed: number;
  window: string;
  tickets: number;
  seconds: number;
  frames: number;
  fps: number;
  frameMsMean: number;
  frameMsP95: number;
  frameMsP99: number;
  frameMsMax: number;
  dropped: number;
  droppedPct: number;
  longTasks: number;
  lines: number;
  maxParticles: number;
  agentsAtEnd: number;
}
declare global {
  interface Window {
    __result?: Result;
    __ready?: boolean;
  }
}

// Frame times from requestAnimationFrame; a frame that took n × 16.7 ms dropped n - 1.
const FRAME = 1000 / 60;
const deltas: number[] = [];
let longTasks = 0;
new PerformanceObserver((l) => (longTasks += l.getEntries().filter((e) => e.duration > 50).length)).observe({ entryTypes: ["longtask"] });

let measuring = false;
let last = 0;
const loop = (t: number) => {
  if (measuring && last) deltas.push(t - last);
  last = t;
  requestAnimationFrame(loop);
};
requestAnimationFrame(loop);

window.__ready = true;
// Starts when the driver says so, after the first draw has settled.
setTimeout(() => {
  measuring = true;
  const t0 = performance.now();
  schedule(
    toSseEvents(inWindow),
    speed,
    (e) => {
      const p = JSON.parse(e.data) as ReplayLine;
      store.apply(p, performance.now());
    },
    undefined,
    () =>
      // The last particles finish their trip, then the numbers.
      setTimeout(() => {
        measuring = false;
        const seconds = (performance.now() - t0) / 1000;
        const sorted = [...deltas].sort((a, b) => a - b);
        const pct = (p: number) => sorted[Math.min(sorted.length - 1, Math.floor(p * sorted.length))];
        const dropped = deltas.reduce((n, d) => n + (d > 1.5 * FRAME ? Math.round(d / FRAME) - 1 : 0), 0);
        const frames = deltas.length;
        window.__result = {
          renderer,
          speed,
          window: `${from}:00-${to}:00`,
          tickets,
          seconds: +seconds.toFixed(1),
          frames,
          fps: +(frames / seconds).toFixed(1),
          frameMsMean: +(deltas.reduce((a, b) => a + b, 0) / frames).toFixed(1),
          frameMsP95: +pct(0.95).toFixed(1),
          frameMsP99: +pct(0.99).toFixed(1),
          frameMsMax: +sorted[sorted.length - 1].toFixed(1),
          dropped,
          droppedPct: +((100 * dropped) / (frames + dropped)).toFixed(1),
          longTasks,
          lines: inWindow.length,
          maxParticles: store.maxParticles,
          agentsAtEnd: store.agents.size,
        };
      }, 1000),
  );
}, 1500);
