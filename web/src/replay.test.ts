import { test } from "node:test";
import assert from "node:assert/strict";
import { parseReplay, schedule, toSseEvents, playReplay, load, type Clock, type ReplayLine } from "./replay.ts";
import { SseParser, type SseEvent } from "./sse.ts";
import { generateDay } from "../scripts/generate-day.ts";

const line = (source: ReplayLine["source"], id: string, at: string): ReplayLine => ({ source, id, event: { id, at } });

test("the URL turns a replay on, and nothing else does", () => {
  assert.equal(parseReplay(""), null);
  assert.equal(parseReplay("?speed=10"), null);
  assert.deepEqual(parseReplay("?replay=generated"), { day: "generated", speed: 1 });
  assert.deepEqual(parseReplay("?replay=2026-11-27&speed=600"), { day: "2026-11-27", speed: 600 });
  assert.deepEqual(parseReplay("?speed=2.5&replay=generated"), { day: "generated", speed: 2.5 });
  for (const bad of ["?replay=", "?replay=yesterday", "?replay=2026-02-30", "?replay=2026-1-1", "?replay=generated&speed=0", "?replay=generated&speed=-1", "?replay=generated&speed=fast", "?replay=generated&speed=1e9", "?replay=generated&speed="]) {
    assert.ok("error" in (parseReplay(bad) ?? {}), bad);
  }
});

test("a line is what the stream sends: event is the source, data has source, id and event, id is the cursor", () => {
  const out = toSseEvents([line("regisseur", "R1", "2026-01-01T00:00:00Z"), line("mime", "M1", "2026-01-01T00:00:01Z"), line("regisseur", "R2", "2026-01-01T00:00:02Z"), line("barre", "B1", "2026-01-01T00:00:03Z")]);
  assert.deepEqual(out.map((o) => o.event.event), ["regisseur", "mime", "regisseur", "barre"]);
  assert.deepEqual(out.map((o) => o.event.id), ["r=R1;m=", "r=R1;m=M1", "r=R2;m=M1", "B1"]);
  assert.deepEqual(JSON.parse(out[1].event.data), { source: "mime", id: "M1", event: { id: "M1", at: "2026-01-01T00:00:01Z" } });
  // What the page's parser makes of the wire form is the same thing.
  const p = new SseParser();
  const [wire] = out.slice(0, 1).map((o) => `id: ${o.event.id}\nevent: ${o.event.event}\ndata: ${o.event.data}\n\n`);
  const [parsed] = p.push(wire);
  assert.deepEqual(parsed, out[0].event);
});

function fakeClock() {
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
  const advance = (ms: number) => {
    const to = now + ms;
    for (;;) {
      timers.sort((a, b) => a.at - b.at);
      const t = timers[0];
      if (!t || t.at > to) break;
      timers.shift();
      now = t.at;
      t.f();
    }
    now = to;
  };
  return { clock, advance, pending: () => timers.length };
}

test("lines keep their spacing, divided by the speed", () => {
  const evs = toSseEvents([line("regisseur", "1", "2026-01-01T00:00:00Z"), line("mime", "2", "2026-01-01T00:00:10Z"), line("mime", "3", "2026-01-01T00:00:10Z"), line("regisseur", "4", "2026-01-01T00:01:00Z")]);
  const c = fakeClock();
  const got: string[] = [];
  let done = false;
  schedule(evs, 10, (e) => got.push(`${c.clock.now()}:${e.event}`), c.clock, () => (done = true));
  assert.deepEqual(got, ["0:regisseur"]);
  c.advance(999);
  assert.equal(got.length, 1);
  c.advance(1);
  assert.deepEqual(got.slice(1), ["1000:mime", "1000:mime"]);
  c.advance(4999);
  assert.equal(done, false);
  c.advance(1);
  assert.equal(got.length, 4);
  assert.equal(done, true);
});

test("a stop ends it", () => {
  const evs = toSseEvents([line("regisseur", "1", "2026-01-01T00:00:00Z"), line("mime", "2", "2026-01-01T00:00:10Z")]);
  const c = fakeClock();
  const got: SseEvent[] = [];
  const stop = schedule(evs, 1, (e) => got.push(e), c.clock);
  stop();
  c.advance(60_000);
  assert.equal(got.length, 1);
  assert.equal(c.pending(), 0);
});

test("a day from the server is played through the same handlers as the live stream, and nothing is written", async () => {
  const calls: { url: string; method?: string }[] = [];
  const history = {
    day: "2026-11-27", cap: 50000, truncated: true, count: 2,
    lines: [line("regisseur", "R1", "2026-11-27T10:00:00Z"), line("mime", "M1", "2026-11-27T10:00:30Z")],
    barre: { available: true, since: "2026-11-27T09:00:00Z", lines: [line("barre", "B1", "2026-11-27T10:00:10Z")] },
  };
  const f = (async (url: string, init?: RequestInit) => {
    calls.push({ url, method: init?.method });
    return new Response(JSON.stringify(history), { status: 200 });
  }) as unknown as typeof fetch;
  const c = fakeClock();
  const events: string[] = [];
  const conn: boolean[] = [];
  let note: string | undefined;
  playReplay({ day: "2026-11-27", speed: 30 }, { onEvent: (e) => events.push(e.event), onConnection: (up) => conn.push(up), onNote: (n) => (note = n) }, f, c.clock);
  await new Promise((r) => setTimeout(r, 10));
  c.advance(2000);
  assert.deepEqual(calls, [{ url: "/api/history?day=2026-11-27", method: undefined }]);
  assert.deepEqual(conn, [true]);
  assert.deepEqual(events, ["status", "status", "regisseur", "barre", "mime"]);
  assert.match(note ?? "", /more than 50000/);
  assert.match(note ?? "", /since 2026-11-27 09:00:00 UTC/);
});

test("a day the server refuses is said, not played", async () => {
  const f = (async () => new Response(JSON.stringify({ error: "regisseur's viewer socket is down", tool: "regisseur" }), { status: 503 })) as unknown as typeof fetch;
  await assert.rejects(load({ day: "2026-11-27", speed: 1 }, f), /regisseur's viewer socket is down/);
  const why: string[] = [];
  playReplay({ day: "2026-11-27", speed: 1 }, { onEvent: () => {}, onConnection: (up, w) => !up && why.push(w ?? "") }, f);
  await new Promise((r) => setTimeout(r, 10));
  assert.deepEqual(why, ["the day couldn't be loaded: regisseur's viewer socket is down"]);
});

test("the generated day is made once and the same each time", async () => {
  const a = generateDay();
  assert.deepEqual(a, generateDay());
  assert.notDeepEqual(a, generateDay({ seed: 2 }));
  const { lines } = await load({ day: "generated", speed: 1 });
  assert.deepEqual(lines, a);
});

test("the replay banner is one line: day, speed, and its own note shortened", async () => {
  const { replayBanner } = await import("./replay.ts");
  assert.equal(replayBanner({ day: "2026-12-11", speed: 600 }), "Replay · 2026-12-11 · 600×");
  assert.equal(replayBanner({ day: "generated", speed: 1 }), "Replay · a made-up day · 1×");
  const b = replayBanner({ day: "2026-12-11", speed: 600 }, `barre's refusals are only those since 2026-12-11 08:00:00 UTC; ${"x".repeat(300)}`);
  assert.ok(b.startsWith("Replay · 2026-12-11 · 600× · barre's refusals are only"));
  assert.ok(b.endsWith("…"));
  assert.ok(b.length < 160 && !b.includes("\n"));
});
