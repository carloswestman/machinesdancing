// A frame meter for measuring the page: only when the address has `?perf=SECONDS`. It counts
// requestAnimationFrame intervals and long tasks for that many seconds from the first line the
// graph gets, and the time the canvas spent drawing, then leaves the numbers in `window.__perf`
// (web/spike/measure.mjs reads them). Without `perf` in the address it does nothing at all.

export interface PerfResult {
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
  draws: number;
  drawMsMean: number;
  drawMsMax: number;
  lines: number;
  agentsAtEnd: number;
}

declare global {
  interface Window {
    __perf?: PerfResult;
  }
}

const param = new URLSearchParams(location.search).get("perf");
const seconds = param === null ? 0 : Number(param) || 30;
export const perfOn = seconds > 0;

let draws = 0;
let drawMs = 0;
let drawMax = 0;
/** The canvas calls this with how long a draw took. */
export function noteDraw(ms: number) {
  if (!perfOn) return;
  draws++;
  drawMs += ms;
  drawMax = Math.max(drawMax, ms);
}

let started = false;
/** Called with the graph's counts whenever it changes; the first call starts the meter. */
export function notePerf(lines: () => number, agents: () => number) {
  if (!perfOn || started || lines() === 0) return;
  started = true;
  const FRAME = 1000 / 60;
  const deltas: number[] = [];
  let longTasks = 0;
  new PerformanceObserver((l) => (longTasks += l.getEntries().filter((e) => e.duration > 50).length)).observe({ entryTypes: ["longtask"] });
  const t0 = performance.now();
  let last = 0;
  const loop = (t: number) => {
    if (last) deltas.push(t - last);
    last = t;
    if ((performance.now() - t0) / 1000 < seconds) return void requestAnimationFrame(loop);
    const s = (performance.now() - t0) / 1000;
    const sorted = [...deltas].sort((a, b) => a - b);
    const pct = (p: number) => sorted[Math.min(sorted.length - 1, Math.floor(p * sorted.length))] ?? 0;
    const dropped = deltas.reduce((n, d) => n + (d > 1.5 * FRAME ? Math.round(d / FRAME) - 1 : 0), 0);
    const frames = deltas.length;
    window.__perf = {
      seconds: +s.toFixed(1),
      frames,
      fps: +(frames / s).toFixed(1),
      frameMsMean: +(deltas.reduce((a, b) => a + b, 0) / Math.max(1, frames)).toFixed(1),
      frameMsP95: +pct(0.95).toFixed(1),
      frameMsP99: +pct(0.99).toFixed(1),
      frameMsMax: +(sorted[sorted.length - 1] ?? 0).toFixed(1),
      dropped,
      droppedPct: +((100 * dropped) / Math.max(1, frames + dropped)).toFixed(1),
      longTasks,
      draws,
      drawMsMean: +(drawMs / Math.max(1, draws)).toFixed(2),
      drawMsMax: +drawMax.toFixed(1),
      lines: lines(),
      agentsAtEnd: agents(),
    };
  };
  requestAnimationFrame(loop);
}
