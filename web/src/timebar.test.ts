import { test } from "node:test";
import assert from "node:assert/strict";
import { MAX_DAYS, makeDay, group, playheadAt, playheadFrac, hourLabels, Travel, countUpTo, dayOf, markOf, stamp, windowOf, type Mark, type TravelDeps, type TravelState } from "./timebar.ts";
import type { Presence } from "./trend.ts";
import type { Clock, ReplayLine } from "./replay.ts";

const T0 = Date.parse("2026-11-29T12:00:00Z");
const at = (iso: string) => Date.parse(`${iso}Z`);
const mime = (id: string, iso: string, extra: Record<string, unknown> = {}): ReplayLine => ({ source: "mime", id, event: { id, at: `${iso}Z`, from: "worker:a", to: "system", type: "progress", ...extra } });
const reg = (id: string, iso: string, extra: Record<string, unknown> = {}): ReplayLine => ({ source: "regisseur", id, event: { id, at: `${iso}Z`, event: "turn.started", vm: "a", ticket: "t-1", ...extra } });

function rig(days: Record<string, ReplayLine[]>, extra: Partial<TravelDeps> = {}) {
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
    ...extra,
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
  // Then nothing is said about the quiet until now, and it isn't cut short: still playing at 1×.
  assert.deepEqual(r.log, ["c"]);
  await r.advance(3_600_000);
  assert.equal(r.state().live, false);
  assert.equal(r.state().playing, true);
  assert.ok(!(r.log as string[]).some((x) => x.startsWith("say:")));
  // At 600× it reaches now in about 12 s, and goes live by itself.
  r.travel.setSpeed(600);
  await r.advance(14_000);
  assert.equal(r.state().live, true);
  assert.ok(!(r.log as string[]).some((x) => x.startsWith("say:")), r.log.join("|"));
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

test("a quiet stretch takes the time it takes: two hours at 1×, 12 s at 600×, nothing skipped or said", async () => {
  const lines = [mime("a", "2026-11-29T09:00:00"), mime("b", "2026-11-29T11:00:00")];
  const r = rig({ "2026-11-29": lines });
  r.travel.seek(at("2026-11-29T09:00:00"));
  await r.advance(0);
  r.clear();
  await r.advance(7_199_000);
  assert.ok(!r.log.includes("b"), "no jump");
  assert.ok(!r.log.some((x) => x.startsWith("say:")));
  assert.ok(Math.abs(r.state().at - at("2026-11-29T10:59:59")) <= 250);
  await r.advance(1_000);
  assert.ok(r.log.includes("b"));
  assert.ok(!r.log.some((x) => x.startsWith("say:")));

  const q = rig({ "2026-11-29": lines });
  q.travel.seek(at("2026-11-29T09:00:00"), false);
  await q.advance(0);
  q.travel.setSpeed(600);
  q.travel.play();
  q.clear();
  await q.advance(11_900);
  assert.ok(!q.log.includes("b"));
  await q.advance(200);
  assert.ok(q.log.includes("b"));
  assert.ok(!q.log.some((x) => x.startsWith("say:")));
});

test("the playhead is computed from the playback clock, in proportion to time", () => {
  const c = { at: 1_000_000, when: 5_000, speed: 600 };
  assert.equal(playheadAt(c, 5_000), 1_000_000);
  assert.equal(playheadAt(c, 5_016), 1_000_000 + 16 * 600);
  assert.equal(playheadAt(c, 6_000), 1_000_000 + 600_000);
  // Frames 16 ms apart move it the same distance each, whatever React did between.
  const a = playheadAt(c, 5_100);
  const b = playheadAt(c, 5_116);
  const d = playheadAt(c, 5_132);
  assert.equal(b - a, d - b);
  // As a fraction of a bar: 1 h wide at the start; clamped.
  assert.equal(playheadFrac({ at: 0, when: 0, speed: 1 }, 1_800_000, 0, 3_600_000), 0.5);
  assert.equal(playheadFrac({ at: 0, when: 0, speed: 1 }, 7_200_000, 0, 3_600_000), 1);
  assert.equal(playheadFrac({ at: 0, when: 10, speed: 1 }, 0, 0, 3_600_000), 0);
});

test("the playback clock is in the state while playing, and not when paused", async () => {
  const r = rig({ "2026-11-29": [mime("a", "2026-11-29T09:00:00")] });
  r.travel.seek(at("2026-11-29T09:00:00"));
  await r.advance(1_000);
  assert.deepEqual(r.state().play, { at: at("2026-11-29T09:00:00"), when: 0, speed: 1 });
  r.travel.setSpeed(60);
  assert.deepEqual(r.state().play, { at: at("2026-11-29T09:00:00") + 1_000, when: 1_000, speed: 60 });
  r.travel.pause();
  assert.equal(r.state().play, undefined);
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
  r.travel.setSpeed(60);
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

test("a day picked while playing takes the moment watched with it, at the same time of day, and keeps playing", async () => {
  const r = rig({
    "2026-11-27": [mime("x", "2026-11-27T07:27:30")],
    "2026-11-28": [mime("a", "2026-11-28T07:27:30"), mime("b", "2026-11-28T07:40:00")],
  });
  r.travel.setView({ day: "2026-11-28" });
  r.travel.seek(at("2026-11-28T07:27:00"));
  await r.advance(0);
  r.travel.setSpeed(60);
  assert.equal(r.state().playing, true);
  await r.advance(10_000); // 10 minutes of the record
  const before = r.state().play!;
  assert.equal(dayOf(before.at), "2026-11-28");
  r.travel.setView({ day: "2026-11-27" });
  await r.advance(0);
  assert.deepEqual(r.state().view, { day: "2026-11-27" });
  assert.equal(r.state().playing, true);
  assert.equal(r.state().speed, 60);
  await r.advance(5_000);
  assert.deepEqual(r.state().view, { day: "2026-11-27" });
  const p = r.state().play!;
  assert.equal(dayOf(p.at), "2026-11-27");
  assert.equal(p.speed, 60);
  // Paused stays paused, and the moment is 24 h earlier.
  r.travel.pause();
  const at0 = r.state().at;
  r.travel.setView({ day: "2026-11-26" });
  await r.advance(0);
  assert.equal(r.state().playing, false);
  assert.equal(r.state().at, at0 - 86_400_000);
  assert.deepEqual(r.state().view, { day: "2026-11-26" });
});

test("a refused lookup is one mark naming the name, A and AAAA together", () => {
  const e = (type: number, at = "2026-11-29T10:00:00Z") => ({ source: "barre" as const, id: String(type), event: { at, event: "dns", name: "www.apple.com", type, answer: "NXDOMAIN", vm: "a" } });
  assert.equal(markOf(e(1))?.text, "barre refused www.apple.com: name not allowed");
  const day = makeDay([e(1), e(28), e(1, "2026-11-29T10:00:09Z")], undefined, 0);
  assert.equal(day.marks.length, 2);
});

test("pause while live stops the graph at about now: not live, not playing; Play then plays on from there", async () => {
  const r = rig({ "2026-11-29": [mime("a", "2026-11-29T11:59:00")] });
  assert.equal(r.state().live, true);
  r.travel.pause();
  await r.advance(0);
  const s = r.state();
  assert.equal(s.live, false);
  assert.equal(s.playing, false);
  assert.ok(Math.abs(s.at - T0) < 5_000, "at about the current time");
  r.travel.setSpeed(60);
  r.travel.play();
  assert.equal(r.state().playing, true);
  assert.equal(r.state().speed, 60);
  assert.equal(r.state().play?.at, s.at);
});

test("a live page is seeded once with the latest lines of the history, and not a page in the past", async () => {
  const lines = Array.from({ length: 50 }, (_, i) => mime(`m${i}`, `2026-11-29T10:${String(i).padStart(2, "0")}:00`));
  const seeds: string[][] = [];
  const r = rig({ "2026-11-29": lines }, { seed: (l) => seeds.push(l.map((x) => x.id)) });
  await r.travel.cover();
  await r.travel.cover();
  assert.equal(seeds.length, 1);
  assert.equal(seeds[0].at(-1), "m49");
  assert.ok(seeds[0].length >= 30);
  assert.deepEqual(seeds[0], [...seeds[0]].sort((a, b) => Number(a.slice(1)) - Number(b.slice(1))), "oldest first");
});
