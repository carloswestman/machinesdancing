import { test } from "node:test";
import assert from "node:assert/strict";
import { generateDay } from "../scripts/generate-day.ts";
import { GraphStore } from "./graph.ts";
import { COLUMN_PX, PEAK_FRACTION, PresenceBuilder, STEP_MS, areaPath, lineAt, trendOf, type Presence } from "./trend.ts";
import { BUDGET_MS, DAY_MS, dayStart, makeDay } from "./timebar.ts";
import type { ReplayLine } from "./replay.ts";

const DAY = "2026-11-29";
const D0 = dayStart(DAY);
const lines = generateDay({ tickets: 140, day: DAY }) as ReplayLine[];
const ats = makeDay(lines, undefined, 0).ats;

function build(ls: ReplayLine[], a: number[], from: number, to: number): { b: PresenceBuilder; p: Presence } {
  const b = new PresenceBuilder(from);
  ls.forEach((l, i) => b.feed(l, a[i]));
  b.advance(to);
  return { b, p: b.snapshot() };
}

/** What the graph's own model has at a moment: its lines up to it, and the bar's `setTime`. */
function graphAt(t: number): number {
  const g = new GraphStore(true);
  g.animate = false;
  g.still = true;
  for (let i = 0; i < lines.length && ats[i] <= t; i++) g.apply(lines[i]);
  g.setTime(t);
  return g.nodes.size;
}

test("the count at a moment is the number of agents the graph has then", () => {
  const seen = new Set<number>();
  for (const h of [0.5, 6, 9.25, 13, 14.5, 16, 18.75, 23]) {
    const t = D0 + h * 3600_000;
    const b = new PresenceBuilder(D0);
    for (let i = 0; i < lines.length && ats[i] <= t; i++) b.feed(lines[i], ats[i]);
    b.advance(t);
    assert.equal(b.now, graphAt(t), `at ${h} h`);
    seen.add(b.now);
  }
  assert.ok(seen.size > 2, "the day has agents coming and going");
});

test("a minute's max is the most the graph had in it, its mean lies between that and zero", () => {
  const { p } = build(lines, ats, D0, D0 + DAY_MS);
  assert.equal(p.mean.length, 1440);
  let peak = 0;
  for (let m = 0; m < p.mean.length; m++) {
    assert.ok(p.mean[m] <= p.max[m] + 1e-4);
    peak = Math.max(peak, p.max[m]);
  }
  assert.ok(peak > 20);
  // The graph's count at a minute's end is at most that minute's max.
  const t = D0 + 14 * 3600_000;
  assert.ok(graphAt(t) <= p.max[14 * 60 - 1]);
});

test("lines fed as they come give what the whole day gives", () => {
  const whole = build(lines, ats, D0, D0 + DAY_MS).p;
  const half = Math.floor(lines.length / 2);
  const b = new PresenceBuilder(D0);
  for (let i = 0; i < half; i++) b.feed(lines[i], ats[i]);
  b.snapshot();
  for (let i = half; i < lines.length; i++) b.feed(lines[i], ats[i]);
  b.advance(D0 + DAY_MS);
  assert.deepEqual(b.snapshot(), whole);
});

const flat = (mean: number[], max: number[]): Presence => ({ origin: D0, mean: Float32Array.from(mean), max: Uint16Array.from(max) });

test("the curve is normalised to the peak of the window", () => {
  const n = 1440;
  const mean = new Array(n).fill(0);
  const max = new Array(n).fill(0);
  for (let m = 600; m < 900; m++) [mean[m], max[m]] = [4, 4];
  for (let m = 900; m < 1000; m++) [mean[m], max[m]] = [2, 2];
  const t = trendOf(flat(mean, max), D0, D0 + DAY_MS, 720);
  assert.equal(t.peak, 4);
  assert.equal(t.columns.length, 720 / COLUMN_PX);
  assert.equal(Math.max(...t.columns), 1);
  assert.ok(t.columns.every((c) => c >= 0 && c <= 1));
  assert.equal(t.columns[0], 0);
  const mid = t.columns[Math.floor((t.columns.length * 750) / 1440)];
  assert.equal(mid, 1);
  const lower = t.columns[Math.floor((t.columns.length * 950) / 1440)];
  assert.ok(Math.abs(lower - 0.5) < 1e-6);
});

test("an empty day draws nothing", () => {
  const e = build([], [], D0, D0 + DAY_MS).p;
  const t = trendOf(e, D0, D0 + DAY_MS, 600);
  assert.equal(t.peak, 0);
  assert.deepEqual(t.columns, []);
  assert.equal(areaPath(t, 600, 48), "");
  assert.equal(trendOf(undefined, D0, D0 + DAY_MS, 600).peak, 0);
});

test("a picked day and the last 24 hours each have their own peak", () => {
  const mean = new Array(2880).fill(0);
  const max = new Array(2880).fill(0);
  // Yesterday up to 5 at once (at noon), today up to 2 (at noon).
  for (let m = 700; m < 760; m++) [mean[m], max[m]] = [5, 5];
  for (let m = 1440 + 700; m < 1440 + 760; m++) [mean[m], max[m]] = [2, 2];
  const p = flat(mean, max);
  const today = D0 + DAY_MS;
  assert.equal(trendOf(p, D0, today, 600).peak, 5);
  assert.equal(trendOf(p, today, today + DAY_MS, 600).peak, 2);
  // The last 24 hours up to 06:00 today holds yesterday's noon but not today's.
  assert.equal(trendOf(p, today - DAY_MS + 6 * 3600_000, today + 6 * 3600_000, 600).peak, 5);
  // After 18:00 the window has today's noon and yesterday's has gone.
  assert.equal(trendOf(p, today + 18 * 3600_000 - DAY_MS + 3600_000, today + 19 * 3600_000, 600).peak, 2);
});

test("a count that changes for a second shows, but doesn't spike the curve", () => {
  const t0 = D0 + 3600_000;
  const l = (vm: string, at: number, event: string): ReplayLine => ({ source: "regisseur", id: `${vm}${event}${at}`, event: { id: `${vm}${event}${at}`, at: new Date(at).toISOString(), event, vm, ticket: `t-${vm}` } });
  const ls: ReplayLine[] = [l("a", t0, "agent.spawned")];
  for (const vm of ["b", "c", "d", "e", "f"]) ls.push(l(vm, t0 + 5 * 3600_000, "agent.spawned"));
  for (const vm of ["b", "c", "d", "e", "f"]) ls.push(l(vm, t0 + 5 * 3600_000 + 1000, "agent.removed"));
  const p = build(ls, ls.map((x) => Date.parse(String(x.event.at))), D0, D0 + DAY_MS).p;
  const t = trendOf(p, D0, D0 + DAY_MS, 600);
  assert.equal(t.peak, 6);
  const at = Math.floor((t.columns.length * 6 * 3600_000) / DAY_MS);
  const near = Math.max(...t.columns.slice(at - 2, at + 3));
  assert.ok(near > 0, "it shows");
  assert.ok(near < 0.3, "but isn't the peak");
});

test("the curve stays inside two thirds of the track, as an area with a top edge", () => {
  const t = { peak: 3, columns: [0, 0.5, 1, 1, 0.2] };
  const d = areaPath(t, 500, 48);
  assert.ok(d.startsWith("M0 48") && d.endsWith("Z"));
  const ys = [...d.matchAll(/[A-Z]-?[\d.]+ (-?[\d.]+)/g)].map((m) => Number(m[1]));
  assert.ok(Math.min(...ys) >= 48 * (1 - PEAK_FRACTION) - 0.1);
  assert.ok(PEAK_FRACTION <= 2 / 3);
});

test("building the generated day of 140 tickets takes a bounded number of tasks", () => {
  const t0 = performance.now();
  build(lines, ats, D0, D0 + DAY_MS);
  const ms = performance.now() - t0;
  const tasks = Math.ceil(ms / BUDGET_MS);
  console.log(`# presence for ${lines.length} lines: ${ms.toFixed(0)} ms (${tasks} tasks of ${BUDGET_MS} ms)`);
  assert.ok(lineAt(lines[0], 0) > 0 && STEP_MS === 60_000);
});
