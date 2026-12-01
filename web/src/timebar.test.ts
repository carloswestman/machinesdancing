import { test } from "node:test";
import assert from "node:assert/strict";
import { MAX_DAYS, group, hourLabels, Travel, countUpTo, dayOf, markOf, stamp, windowOf, type Mark, type TravelDeps, type TravelState } from "./timebar.ts";
import type { Presence } from "./trend.ts";
import type { Clock, ReplayLine } from "./replay.ts";

const T0 = Date.parse("2026-11-29T12:00:00Z");
const at = (iso: string) => Date.parse(`${iso}Z`);
const mime = (id: string, iso: string, extra: Record<string, unknown> = {}): ReplayLine => ({ source: "mime", id, event: { id, at: `${iso}Z`, from: "worker:a", to: "system", type: "progress", ...extra } });
const reg = (id: string, iso: string, extra: Record<string, unknown> = {}): ReplayLine => ({ source: "regisseur", id, event: { id, at: `${iso}Z`, event: "turn.started", vm: "a", ticket: "t-1", ...extra } });

function rig(days: Record<string, ReplayLine[]>) {
  let now = 0;
  const timers: { at: number; f: () => void }[] = [];
  const clock: Clock = {
    now: () => now,
    setTimeout: (f, ms) => {
      const t = { at: now + ms, f };
      timers.push(t);
      return t;
    },
    clearTimeout: (t) => {
      const i = timers.indexOf(t as (typeof timers)[number]);
      if (i >= 0) timers.splice(i, 1);
    },
  };
  const log: string[] = [];
  const fetched: string[] = [];
  let states: TravelState[] = [];
  let marks: Mark[] = [];
  let lives = 0;
  let trends: Presence | undefined;
  const deps: TravelDeps = {
    loadDay: async (day) => {
      fetched.push(day);
      return { lines: days[day] ?? [] };
    },
    reset: (past) => log.push(`reset:${past ? "past" : "live"}`),
    line: (l, feed) => log.push(`${l.id}${feed ? "" : "~"}`),
    startLive: () => {
      lives++;
      log.push("live-open");
      return () => log.push("live-close");
    },
    say: (text) => log.push(`say:${text}`),
    still: (on) => log.push(`still:${on}`),
    watch: () => {},
    onState: (s) => states.push(s),
    onMarks: (m) => (marks = m),
    onTrend: (p) => (trends = p),
    clock,
    wall: () => T0 + now,
  };
  const advance = async (ms: number) => {
    const to = now + ms;
    for (;;) {
      await new Promise((r) => setImmediate(r));
      timers.sort((a, b) => a.at - b.at);
      const t = timers[0];
      if (!t || t.at > to) break;
      timers.shift();
      now = t.at;
      t.f();
    }
    now = to;
    await new Promise((r) => setImmediate(r));
  };
  const travel = new Travel(deps);
  return { travel, advance, log, fetched, state: () => travel.state, marks: () => marks, trend: () => trends, lives: () => lives, clear: () => log.splice(0) };
}

test("the bar covers the last 24 hours, or a day", () => {
  assert.deepEqual(windowOf({}, T0), { start: T0 - 86_400_000, end: T0 });
  assert.deepEqual(windowOf({ day: "2026-11-27" }, T0), { start: at("2026-11-27T00:00:00"), end: at("2026-11-28T00:00:00") });
  assert.equal(windowOf({ day: "2026-11-29" }, T0).end, T0);
  assert.equal(stamp(T0), "2026-11-29 12:00:00 UTC");
  assert.equal(countUpTo([1, 2, 2, 5], 2), 3);
  assert.equal(countUpTo([1, 2, 2, 5], 0), 0);
});

test("questions, blocks and refusals are marks; the rest are not", () => {
  assert.equal(markOf(mime("1", "2026-11-29T10:00:00", { to: "human", type: "question", body: { text: "which?" } }))?.kind, "question");
  assert.equal(markOf(mime("2", "2026-11-29T10:00:00", { outcome: "refused", reason: "no" }))?.kind, "refused");
  assert.equal(markOf(reg("3", "2026-11-29T10:00:00", { event: "agent.blocked", reason: "budget" }))?.kind, "blocked");
  assert.equal(markOf(reg("4", "2026-11-29T10:00:00", { event: "ticket.state", to: "blocked" }))?.kind, "blocked");
  assert.equal(markOf({ source: "barre", id: "5", event: { at: "2026-11-29T10:00:00Z", decision: "refuse", name: "x.example" } })?.kind, "refused");
  assert.equal(markOf({ source: "barre", id: "6", event: { at: "2026-11-29T10:00:00Z", decision: "allow" } }), undefined);
  assert.equal(markOf(reg("7", "2026-11-29T10:00:00")), undefined);
});

test("a seek applies the day up to the moment at once, with nothing travelling, then plays on", async () => {
  const r = rig({ "2026-11-29": [reg("a", "2026-11-29T10:00:00"), mime("b", "2026-11-29T10:00:10"), mime("c", "2026-11-29T10:00:40")] });
  r.clear();
  r.travel.seek(at("2026-11-29T10:00:20"));
  assert.equal(r.state().live, false);
  await r.advance(0);
  assert.deepEqual(r.log, ["live-close", "still:true", "reset:past", "a", "b", "still:false"]);
  assert.equal(r.state().playing, true);
  r.clear();
  await r.advance(19_000);
  assert.deepEqual(r.log, []);
  await r.advance(1_000);
  // Then there is nothing until now, which is long: back to live.
  assert.deepEqual(r.log.slice(0, 1), ["c"]);
  assert.match(r.log[1], /^say:Nothing has happened since 10:00:40 UTC: back to live/);
  assert.equal(r.state().live, true);
});

test("forward in the same day applies only what is between; backward starts again", async () => {
  const lines = [0, 10, 20, 30, 40].map((s) => mime(`m${s}`, `2026-11-29T09:00:${String(s).padStart(2, "0")}`));
  const r = rig({ "2026-11-29": lines });
  r.travel.seek(at("2026-11-29T09:00:15"), false);
  await r.advance(0);
  r.clear();
  r.travel.seek(at("2026-11-29T09:00:35"), false);
  await r.advance(0);
  assert.deepEqual(r.log.filter((x) => x.startsWith("m") || x.startsWith("reset")), ["m20~", "m30~"].map((x) => x.replace("~", "")).map((x) => x));
  r.clear();
  r.travel.seek(at("2026-11-29T09:00:05"), false);
  await r.advance(0);
  assert.deepEqual(r.log.filter((x) => x.startsWith("m") || x.startsWith("reset")), ["reset:past", "m0"]);
  assert.equal(r.state().playing, false);
});

test("a drag changes states and nothing plays until it is let go", async () => {
  const r = rig({ "2026-11-29": [mime("a", "2026-11-29T09:00:00"), mime("b", "2026-11-29T09:30:00")] });
  r.travel.scrub(at("2026-11-29T09:10:00"));
  await r.advance(50);
  assert.ok(!r.log.includes("reset:past"), "nothing is applied while the pointer moves");
  r.travel.scrub(at("2026-11-29T11:59:30"));
  await r.advance(5_000);
  assert.ok(r.log.includes("reset:past"), "applied once it pauses");
  assert.equal(r.state().playing, false);
  assert.ok(!r.log.includes("still:false"));
  r.travel.seek(at("2026-11-29T11:59:30"));
  await r.advance(0);
  assert.equal(r.state().playing, true);
  assert.equal(r.log.at(-1), "still:false");
});

test("a day is fetched once and kept, within a limit", async () => {
  const r = rig({});
  for (const d of ["2026-11-20", "2026-11-20", "2026-11-21", "2026-11-22", "2026-11-23", "2026-11-20"]) {
    r.travel.seek(at(`${d}T10:00:00`), false);
    await r.advance(0);
  }
  assert.deepEqual(r.fetched, ["2026-11-20", "2026-11-21", "2026-11-22", "2026-11-23", "2026-11-20"]);
  assert.ok(r.travel.kept.length <= MAX_DAYS);
});

test("an empty stretch at the chosen speed is skipped to the next line, and the feed says so", async () => {
  const r = rig({ "2026-11-29": [mime("a", "2026-11-29T09:00:00"), mime("b", "2026-11-29T09:30:00")] });
  r.travel.seek(at("2026-11-29T09:00:30"));
  await r.advance(300);
  assert.ok(r.log.some((x) => x.startsWith("say:Nothing happened from 09:00:30 to 09:30:00 UTC")), r.log.join("|"));
  assert.ok(r.log.includes("b"));
  // At 60× the same half hour is 30 s: not skipped.
  const q = rig({ "2026-11-29": [mime("a", "2026-11-29T09:00:00"), mime("b", "2026-11-29T09:30:00")] });
  q.travel.seek(at("2026-11-29T09:00:30"), false);
  await q.advance(0);
  q.travel.setSpeed(60);
  q.travel.play();
  q.clear();
  await q.advance(10_000);
  assert.ok(!q.log.some((x) => x.startsWith("say:")));
  await q.advance(20_000);
  assert.ok(q.log.includes("b"));
});

test("playing across midnight fetches the next day", async () => {
  const r = rig({ "2026-11-28": [mime("a", "2026-11-28T23:59:50")], "2026-11-29": [mime("b", "2026-11-29T00:00:10")] });
  r.travel.seek(at("2026-11-28T23:59:40"));
  await r.advance(0);
  assert.deepEqual(r.fetched, ["2026-11-28"]);
  r.clear();
  await r.advance(40_000);
  assert.deepEqual(r.fetched, ["2026-11-28", "2026-11-29"]);
  assert.deepEqual(r.log.filter((x) => /^[ab]$/.test(x)), ["a", "b"]);
  assert.equal(dayOf(r.state().at), "2026-11-29");
});

test("when playback catches up with now, it goes live by itself; Go live does too", async () => {
  const r = rig({ "2026-11-29": [mime("a", "2026-11-29T11:59:00")] });
  r.travel.seek(T0 - 30_000);
  await r.advance(0);
  assert.equal(r.state().live, false);
  r.clear();
  r.travel.setSpeed(10);
  await r.advance(5_000);
  assert.equal(r.state().live, true);
  assert.deepEqual(r.log.filter((x) => x.startsWith("reset") || x.startsWith("live")), ["reset:live", "live-open"]);
  assert.equal(r.lives(), 2);
  r.travel.seek(T0 - 3600_000, false);
  await r.advance(0);
  r.clear();
  r.travel.goLive();
  assert.deepEqual(r.log.filter((x) => x.startsWith("reset") || x.startsWith("live")), ["reset:live", "live-open"]);
  assert.equal(r.state().playing, false);
});

test("pausing stops the lines; a day that can't be loaded is said and the page stays", async () => {
  const r = rig({ "2026-11-29": [mime("a", "2026-11-29T09:00:00"), mime("b", "2026-11-29T09:00:10")] });
  r.travel.seek(at("2026-11-29T09:00:00"));
  await r.advance(0);
  r.travel.pause();
  r.clear();
  await r.advance(60_000);
  assert.deepEqual(r.log, []);
  const f = new Travel({ ...({} as TravelDeps), loadDay: async () => Promise.reject(new Error("HTTP 503")), reset() {}, line() {}, startLive: () => () => {}, say() {}, still() {}, watch() {}, onState() {}, onMarks() {}, clock: { now: () => 0, setTimeout: () => 0, clearTimeout() {} }, wall: () => T0 });
  f.seek(at("2026-11-20T10:00:00"));
  await new Promise((x) => setImmediate(x));
  assert.match(f.state.error ?? "", /2026-11-20 couldn't be loaded: HTTP 503/);
});

test("marks close together are one mark with a count, the heaviest kind showing; hours are labelled every 3 h", () => {
  const start = at("2026-11-29T00:00:00");
  const span = 86_400_000;
  const m = (min: number, kind: Mark["kind"]): Mark => ({ at: start + min * 60_000, kind, text: "" });
  // 600 px for 24 h: 2.4 px a minute, so 14 px is under 6 minutes.
  const g = group([m(100, "refused"), m(102, "refused"), m(104, "question"), m(300, "blocked")], start, span, 600);
  assert.deepEqual(g.map((x) => [x.kind, x.count]), [["question", 3], ["blocked", 1]]);
  assert.deepEqual(hourLabels(at("2026-11-28T22:30:00"), at("2026-11-29T07:00:00")).map((h) => h.text), ["00:00".replace("00:00", "11-29"), "03:00", "06:00"].map((x) => x));
});

test("the bar counts agents from the day's lines: once the day is covered, and as lines come live", async () => {
  const spawn = (id: string, iso: string, vm: string) => reg(id, iso, { event: "agent.spawned", vm, ticket: `t-${vm}` });
  const r = rig({ "2026-11-28": [], "2026-11-29": [spawn("a", "2026-11-29T10:00:00", "a"), spawn("b", "2026-11-29T10:30:00", "b")] });
  await r.travel.cover();
  await r.advance(0);
  const p = r.trend();
  assert.ok(p);
  const m = (iso: string) => Math.floor((at(iso) - p.origin) / 60_000);
  assert.equal(p.max[m("2026-11-29T10:10:00")], 1);
  assert.equal(p.max[m("2026-11-29T10:45:00")], 2);
  r.travel.noteLive(spawn("c", "2026-11-29T12:00:30", "c"));
  await r.advance(500);
  const q = r.trend()!;
  assert.equal(q.max[q.max.length - 1], 3);
});
