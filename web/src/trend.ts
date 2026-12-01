// How many agents were there (W4, part 5, the trend on the time bar). The count at a moment is
// what the graph's own model has at that moment: the same `GraphStore`, fed the same lines, with
// no canvas and no motion, and asked at each minute (`setTime`, as the bar does when it shows a
// moment). So the curve and the graph can't disagree about who is present. This file has no DOM.

import { GraphStore } from "./graph.ts";
import type { ReplayLine } from "./replay.ts";

/** What is kept: one value per minute, and the pixels' columns are made from these. */
export const STEP_MS = 60_000;
/** A column of the curve is this many pixels wide, and the curve is smoothed over three of them (about 12 px). */
export const COLUMN_PX = 4;
/** At its peak the curve reaches this much of the track's height. */
export const PEAK_FRACTION = 0.65;

export interface Presence {
  /** The start of the first minute (ms); `mean[i]` is the minute starting at `origin + i * STEP_MS`. */
  origin: number;
  /** The mean number of agents over each minute (time-weighted), and the most there were at once in it. */
  mean: Float32Array;
  max: Uint16Array;
}

const str = (v: unknown): string => (typeof v === "string" ? v : v == null ? "" : String(v));

/** A line's time, as `makeDay` reads it: the latest so far if it has none. */
export function lineAt(l: ReplayLine, prev: number): number {
  const t = Date.parse(str(l.event.at));
  return Number.isNaN(t) ? prev : Math.max(prev, t);
}

/** Counts the agents present, minute by minute, from lines in time order. Lines may be fed as they come. */
export class PresenceBuilder {
  private graph = new GraphStore(true);
  private mean: number[] = [];
  private max: number[] = [];
  private sum = 0;
  private peak = 0;
  /** The time up to which the minutes are counted, and what is counted since the last minute began. */
  private cursor: number;
  private count = 0;
  private origin: number;
  /** The time of the latest line fed. */
  lastAt: number;

  constructor(from: number) {
    this.origin = Math.floor(from / STEP_MS) * STEP_MS;
    this.cursor = this.lastAt = from;
    this.graph.animate = false;
    this.graph.still = true;
  }

  /** The number the graph has now. */
  get now(): number {
    return this.count;
  }

  private close(through: number) {
    // Minute boundaries up to `through`: the graph is asked at each, as the bar asks it at a moment.
    for (;;) {
      const end = this.origin + (this.mean.length + 1) * STEP_MS;
      if (end > through) break;
      this.sum += this.count * (end - this.cursor);
      this.cursor = end;
      this.graph.setTime(end);
      this.count = this.graph.nodes.size;
      this.peak = Math.max(this.peak, this.count);
      this.mean.push(this.sum / STEP_MS);
      this.max.push(this.peak);
      this.sum = 0;
      this.peak = this.count;
    }
    this.sum += this.count * (through - this.cursor);
    this.cursor = through;
  }

  /** Counts up to a time with no line (idle agents go as the graph would drop them). */
  advance(to: number) {
    if (to <= this.cursor) return;
    this.close(to);
    this.graph.setTime(to);
    this.count = this.graph.nodes.size;
    this.peak = Math.max(this.peak, this.count);
  }

  /** One line, at its time `at` (never before the last). */
  feed(l: ReplayLine, at: number) {
    at = Math.max(at, this.cursor);
    this.close(at);
    this.lastAt = at;
    this.graph.apply(l);
    this.count = this.graph.nodes.size;
    this.peak = Math.max(this.peak, this.count);
  }

  /** What is counted so far, with the minute in progress (as far as it goes). */
  snapshot(): Presence {
    const done = this.mean.length;
    const open = this.cursor - (this.origin + done * STEP_MS);
    const mean = new Float32Array(done + (open > 0 ? 1 : 0));
    const max = new Uint16Array(mean.length);
    mean.set(this.mean);
    max.set(this.max);
    if (open > 0) {
      mean[done] = this.sum / open;
      max[done] = this.peak;
    }
    return { origin: this.origin, mean, max };
  }
}

export interface Trend {
  /** The most agents at once in the window: the curve's full height. 0: nothing to draw. */
  peak: number;
  /** Per column of COLUMN_PX pixels, 0 to 1 of the peak (smoothed). */
  columns: number[];
}

export const EMPTY_TREND: Trend = { peak: 0, columns: [] };

/**
 * The curve for a window of the bar, `width` pixels wide: the minutes' means averaged into columns
 * (a count that changes for a second is a sliver of one), smoothed over three columns, and divided by the
 * most agents at once in the window (so the peak of the day is the full height, and no agents is no curve).
 */
export function trendOf(p: Presence | undefined, start: number, end: number, width: number): Trend {
  if (!p || end <= start || width < COLUMN_PX) return EMPTY_TREND;
  const n = Math.max(1, Math.floor(width / COLUMN_PX));
  const span = end - start;
  const at = (ms: number) => (ms - p.origin) / STEP_MS;
  const raw = new Array<number>(n).fill(0);
  let peak = 0;
  for (let c = 0; c < n; c++) {
    // The minutes (parts of them) under this column, weighted by how much of the column each covers.
    const a = at(start + (span * c) / n);
    const b = at(start + (span * (c + 1)) / n);
    let w = 0;
    let s = 0;
    for (let m = Math.max(0, Math.floor(a)); m < Math.min(p.mean.length, Math.ceil(b)); m++) {
      const cover = Math.min(b, m + 1) - Math.max(a, m);
      if (cover <= 0) continue;
      s += p.mean[m] * cover;
      w += cover;
      if (p.max[m] > peak) peak = p.max[m];
    }
    raw[c] = w > 0 ? s / w : 0;
  }
  if (peak === 0) return EMPTY_TREND;
  const columns = raw.map((_, i) => {
    const v = ((raw[i - 1] ?? raw[i]) + 2 * raw[i] + (raw[i + 1] ?? raw[i])) / 4;
    return Math.min(1, v / peak);
  });
  return { peak, columns };
}

/** The curve as an SVG path (a filled area under a soft top edge) in a box `width` by `height` (the track), or "" for none. */
export function areaPath(t: Trend, width: number, height: number): string {
  const n = t.columns.length;
  if (t.peak === 0 || n === 0) return "";
  const h = height * PEAK_FRACTION;
  const x = (i: number) => ((i + 0.5) / n) * width;
  const y = (i: number) => height - t.columns[i] * h;
  let d = `M0 ${height}L0 ${y(0).toFixed(1)}L${x(0).toFixed(1)} ${y(0).toFixed(1)}`;
  // Midpoints between columns, with the column's value as the control point: a soft edge.
  for (let i = 1; i < n; i++) {
    const mx = (x(i - 1) + x(i)) / 2;
    const my = (y(i - 1) + y(i)) / 2;
    d += `Q${x(i - 1).toFixed(1)} ${y(i - 1).toFixed(1)} ${mx.toFixed(1)} ${my.toFixed(1)}`;
  }
  d += `L${x(n - 1).toFixed(1)} ${y(n - 1).toFixed(1)}L${width} ${y(n - 1).toFixed(1)}L${width} ${height}Z`;
  return d;
}
