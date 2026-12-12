// Going back in time (W4, part 5). The page is live; the time bar lets the human go to any
// moment of the records and watch from there. This is the bar's logic, with no DOM: the moments it
// covers, the marks on it, and `Travel`, which holds what is watched (live, or a moment of a past
// day, playing or paused) and feeds the lines of that moment to the same handlers the live stream
// has. A day's lines are `GET /api/history`; a day is fetched once and kept (at most MAX_DAYS).

import { barreReason, barreTarget, isRefused, LookupRefusals } from "./model.ts";
import { isBarreRefusal, type BarreLine } from "./graph.ts";
import type { Clock, ReplayLine } from "./replay.ts";
import { PresenceBuilder, lineAt, type Presence } from "./trend.ts";

export const SPEEDS = [1, 60, 600, 3600, 14400] as const;
export type Speed = (typeof SPEEDS)[number];
export const HOUR_MS = 3600_000;
export const DAY_MS = 24 * HOUR_MS;
/** A mark's click goes to this long before it. */
export const MARK_LEAD_MS = 10_000;
/** Days kept while the page is open: the last 24 hours span two, and one more for a day picked. */
export const MAX_DAYS = 3;
/** A live page's feed starts with about this many lines of the history. */
export const SEED_LINES = 30;

/** The feed shows at most this many lines of what a seek applied at once. */
export const FEED_TAIL = 300;
/** The longest a task applying lines takes before the page can draw. */
export const BUDGET_MS = 8;
/** Today's day is fetched again when what is kept is older than this. */
export const TODAY_FRESH_MS = 30_000;
/** While dragging, the lines are applied once the pointer has been still this long. */
/** Pause while live stops this far before now, so that it is not taken for live. */
export const PAUSE_LIVE_MS = 1500;
export const SCRUB_PAUSE_MS = 120;
const MAX_MARKS = 2000;

export const dayOf = (ms: number) => new Date(ms).toISOString().slice(0, 10);
export const dayStart = (day: string) => Date.parse(`${day}T00:00:00Z`);

export interface View {
  /** A UTC day picked, `YYYY-MM-DD`; otherwise the last 24 hours. */
  day?: string;
}

/** The moments the bar covers: the last 24 hours up to now, or a picked day (up to now if it is today). */
export function windowOf(view: View, wall: number): { start: number; end: number } {
  if (!view.day || view.day === dayOf(wall)) return { start: wall - DAY_MS, end: wall };
  const start = dayStart(view.day);
  return { start, end: Math.min(wall, start + DAY_MS) };
}

/** `2026-11-29 14:03:22 UTC` */
export function stamp(ms: number): string {
  return `${new Date(ms).toISOString().slice(0, 19).replace("T", " ")} UTC`;
}

export interface Mark {
  at: number;
  kind: "question" | "blocked" | "refused";
  text: string;
  ticket?: string;
}

const str = (v: unknown): string => (typeof v === "string" ? v : v == null ? "" : String(v));

/** What a line is on the bar, if anything: a question for the human, a block, a refusal. */
export function markOf(l: ReplayLine): Mark | undefined {
  const e = l.event;
  const at = Date.parse(str(e.at));
  if (Number.isNaN(at)) return undefined;
  if (l.source === "mime") {
    if (isRefused(e as never)) return { at, kind: "refused", text: `${str(e.from)} → ${str(e.to)}: ${str(e.type)} refused${e.reason ? `: ${str(e.reason)}` : ""}` };
    if (e.type === "question" && e.to === "human") return { at, kind: "question", text: str((e.body as { text?: unknown } | undefined)?.text) || `question from ${str(e.from)}` };
    return undefined;
  }
  if (l.source === "barre") return isBarreRefusal(e as BarreLine) ? { at, kind: "refused", text: `barre refused ${barreTarget(e)}${barreReason(e) ? `: ${barreReason(e)}` : ""}` } : undefined;
  const name = str(e.event);
  if (name === "agent.blocked") return { at, kind: "blocked", text: str(e.reason) || "blocked", ticket: str(e.ticket) || undefined };
  if (name === "ticket.state" && e.to === "blocked") return { at, kind: "blocked", text: str(e.why) || "blocked", ticket: str(e.ticket) || undefined };
  if (name === "not-ready" && e.kind === "check") return { at, kind: "refused", text: `check failed: ${str(e.reason)}`, ticket: str(e.ticket) || undefined };
  return undefined;
}

/** The index of the first of the sorted `ats` that is after `t`: how many lines are at or before it. */
export function countUpTo(ats: number[], t: number): number {
  let lo = 0;
  let hi = ats.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (ats[mid] <= t) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

/** Marks closer than this many pixels are one mark, with a count. */
export const GROUP_PX = 14;
const WEIGHT = { question: 0, blocked: 1, refused: 2 } as const;

export interface Group {
  at: number;
  /** The first and the last time in it. */
  first: number;
  kind: Mark["kind"];
  count: number;
}

/** The marks as drawn: those within `px` of the group before them become one (the heaviest kind, with a count). */
export function group(marks: Mark[], start: number, span: number, width: number, px = GROUP_PX): Group[] {
  const out: Group[] = [];
  for (const m of marks) {
    const x = ((m.at - start) / span) * width;
    const g = out.at(-1);
    if (g && x - ((g.first - start) / span) * width < px) {
      g.count++;
      if (WEIGHT[m.kind] < WEIGHT[g.kind]) g.kind = m.kind;
    } else out.push({ at: m.at, first: m.at, kind: m.kind, count: 1 });
  }
  return out;
}

/** The hours to label along the bar: every 3 h UTC. */
export function hourLabels(start: number, end: number): { at: number; text: string }[] {
  const H3 = 3 * 3600_000;
  const out: { at: number; text: string }[] = [];
  for (let t = Math.ceil(start / H3) * H3; t <= end; t += H3) {
    const iso = new Date(t).toISOString();
    out.push({ at: t, text: iso.slice(11, 13) === "00" ? iso.slice(5, 10) : `${iso.slice(11, 13)}:00` });
  }
  return out;
}



export interface Day {
  lines: ReplayLine[];
  /** The time of each line (ms), never going back. */
  ats: number[];
  marks: Mark[];
  note?: string;
  /** When it was fetched: the clock's time, and the wall's (what its lines can cover). */
  fetched: number;
  fetchedWall: number;
}

export function makeDay(lines: ReplayLine[], note: string | undefined, fetched: number, fetchedWall = fetched): Day {
  const ats: number[] = [];
  const marks: Mark[] = [];
  let prev = 0;
  const lookups = new LookupRefusals();
  for (const l of lines) {
    const t = Date.parse(str(l.event.at));
    prev = Number.isNaN(t) ? prev : Math.max(prev, t);
    ats.push(prev);
    const m = markOf(l);
    if (m && !(l.source === "barre" && lookups.repeats(l.event)) && marks.length < MAX_MARKS) marks.push(m);
  }
  return { lines, ats, marks, note, fetched, fetchedWall };
}

/** The playback clock: the moment watched (`at`) was this at the clock's time `when`, and runs at `speed`. */
export interface PlayClock {
  at: number;
  when: number;
  speed: number;
}

/** The moment watched, at the clock's time `now`. */
export function playheadAt(c: PlayClock, now: number): number {
  return c.at + Math.max(0, now - c.when) * c.speed;
}

/** Where the playhead is on a bar covering `start` for `span` ms, from 0 to 1, at the clock's time `now`. */
export function playheadFrac(c: PlayClock, now: number, start: number, span: number): number {
  return Math.min(1, Math.max(0, (playheadAt(c, now) - start) / Math.max(1, span)));
}

export interface TravelState {
  live: boolean;
  /** The moment watched (ms): meaningful when not live. */
  at: number;
  playing: boolean;
  /** While playing: what the playhead is computed from on every frame (see `playheadAt`). */
  play?: PlayClock;
  speed: Speed;
  /** A day is being fetched, or lines are being applied. */
  busy: boolean;
  /** What to tell about the day watched (a cap, barre's reach). */
  note?: string;
  error?: string;
  view: View;
}

export interface TravelDeps {
  loadDay(day: string, signal: AbortSignal): Promise<{ lines: ReplayLine[]; note?: string }>;
  /** Forget what the page shows, to be a watch of the past (true) or a live page (false). */
  reset(past: boolean): void;
  /** One line. `feed`: whether the feed takes it (a seek applies many and the feed keeps the last few). */
  line(l: ReplayLine, feed: boolean): void;
  /** Opens the live streams; returns what closes them. */
  startLive(): () => void;
  /** The latest lines of the day's history, oldest first, when the page is live and has just loaded them: the feed starts with them. Optional. */
  seed?(lines: ReplayLine[]): void;
  /** Something to say in the feed, at a moment. */
  say(text: string, at: number): void;
  /** Nothing travels while on. */
  still(on: boolean): void;
  /** The moment the page tells now. */
  watch(ms: number): void;
  onState(s: TravelState): void;
  onMarks(m: Mark[]): void;
  /** How many agents there were, minute by minute, for the bar's window (grows as lines come). Optional. */
  onTrend?(p: Presence | undefined): void;
  clock: Clock;
  wall(): number;
  /** The speed to start at (the one remembered); 1 if not given. */
  speed?: Speed;
}

/** What is watched. Calls are cheap and the newest wins: a seek abandons the one before it. */
export class Travel {
  private days = new Map<string, Day>();
  private pending = new Map<string, Promise<Day>>();
  private abort = new AbortController();
  private gen = 0;
  private stopLive: (() => void) | undefined;
  private timer: unknown;
  private cur: { day: string; n: number } | undefined;
  private dragging = false;
  private marks: Mark[] = [];
  private liveMarks: Mark[] = [];
  private lookups = new LookupRefusals();
  private s: TravelState;
  private w0 = 0;
  private a0 = 0;
  private lastUi = 0;
  private seeded = false;
  private want = false;
  private scrubTimer: unknown;
  /** The count of agents for the window the bar covers: what was fed to it, per day, and whether it is being built. */
  private presence?: { key: string; builder: PresenceBuilder; fed: Map<string, number>; building: boolean };
  private trendGen = 0;
  private trendAt = 0;
  private trendTimer: unknown;

  private d: TravelDeps;
  constructor(d: TravelDeps) {
    this.d = d;
    this.s = { live: true, at: d.wall(), playing: false, speed: d.speed ?? 1, busy: false, view: {} };
    this.stopLive = d.startLive();
  }

  get state(): TravelState {
    return this.s;
  }

  /** How many days are kept. */
  get kept(): string[] {
    return [...this.days.keys()];
  }

  private set(p: Partial<TravelState>) {
    this.s = { ...this.s, ...p };
    this.d.onState(this.s);
  }

  close() {
    this.gen++;
    this.abort.abort();
    this.d.clock.clearTimeout(this.timer);
    this.d.clock.clearTimeout(this.scrubTimer);
    this.d.clock.clearTimeout(this.trendTimer);
    this.trendGen++;
    this.stopLive?.();
    this.stopLive = undefined;
  }

  /**
   * The day's lines: kept ones, or fetched (once at a time). Today's are fetched again when what is
   * kept was fetched before `need` (the moment the lines are wanted up to) and isn't new.
   */
  private day(day: string, need: number): Promise<Day> {
    const kept = this.days.get(day);
    const today = day === dayOf(this.d.wall());
    if (kept && !(today && kept.fetchedWall < need && this.d.clock.now() - kept.fetched > TODAY_FRESH_MS)) {
      this.days.delete(day);
      this.days.set(day, kept);
      return Promise.resolve(kept);
    }
    let p = this.pending.get(day);
    if (!p) {
      const wallAtAsk = this.d.wall();
      p = this.d.loadDay(day, this.abort.signal).then(
        ({ lines, note }) => {
          const rec = makeDay(lines, note, this.d.clock.now(), wallAtAsk);
          this.days.delete(day);
          this.days.set(day, rec);
          while (this.days.size > MAX_DAYS) {
            const oldest = [...this.days.keys()].find((k) => k !== this.cur?.day && k !== day);
            if (oldest === undefined) break;
            this.days.delete(oldest);
          }
          this.pending.delete(day);
          return rec;
        },
        (e) => {
          this.pending.delete(day);
          throw e;
        },
      );
      this.pending.set(day, p);
    }
    return p;
  }

  /** Loads what the bar covers, for its marks (and so that a seek in it is at once). */
  async cover(view: View = this.s.view): Promise<void> {
    const { start, end } = windowOf(view, this.d.wall());
    const days: string[] = [];
    for (let t = dayStart(dayOf(start)); t < end; t += DAY_MS) days.push(dayOf(t));
    await Promise.all(days.map((x) => this.day(x, end - 300_000).catch(() => undefined)));
    this.publishMarks(view);
    this.seedFeed(end);
    await this.buildTrend(view);
  }

  /** On a live page, once: the latest lines of the history kept (up to now) go to the feed. */
  private seedFeed(end: number) {
    if (this.seeded || !this.s.live || !this.d.seed) return;
    this.seeded = true;
    const now = this.d.wall();
    const out: ReplayLine[] = [];
    const days = [...this.days.entries()].sort((a, b) => (a[0] < b[0] ? -1 : 1));
    for (let i = days.length - 1; i >= 0 && out.length < SEED_LINES * 3; i--) {
      const rec = days[i][1];
      for (let j = rec.lines.length - 1; j >= 0 && out.length < SEED_LINES * 3; j--) if (rec.ats[j] <= Math.min(now, end)) out.push(rec.lines[j]);
    }
    this.d.seed(out.reverse());
  }

  /**
   * Counts the agents over the window (see trend.ts), from the days' lines kept: a task of at most
   * BUDGET_MS at a time, so the page draws in between. A window already counted goes on from where it
   * was (only lines it hasn't had are fed). The newest call wins.
   */
  private async buildTrend(view: View) {
    if (!this.d.onTrend) return;
    const wall = this.d.wall();
    const { start, end } = windowOf(view, wall);
    const key = view.day ?? "last";
    if (this.presence?.key !== key) this.presence = { key, builder: new PresenceBuilder(dayStart(dayOf(start))), fed: new Map(), building: false };
    const p = this.presence;
    const gen = ++this.trendGen;
    p.building = true;
    const days: string[] = [];
    for (let t = dayStart(dayOf(start)); t < end; t += DAY_MS) days.push(dayOf(t));
    let stop = this.d.clock.now() + BUDGET_MS;
    for (const day of days) {
      const rec = this.days.get(day);
      if (!rec) continue;
      const initial = !p.fed.has(day);
      let i = p.fed.get(day) ?? 0;
      while (i < rec.lines.length) {
        if (initial || rec.ats[i] > p.builder.lastAt) p.builder.feed(rec.lines[i], rec.ats[i]);
        p.fed.set(day, ++i);
        if (i < rec.lines.length && this.d.clock.now() >= stop) {
          await new Promise<void>((r) => this.d.clock.setTimeout(r, 0));
          if (gen !== this.trendGen) return;
          stop = this.d.clock.now() + BUDGET_MS;
        }
      }
      p.fed.set(day, rec.lines.length);
    }
    p.building = false;
    this.publishTrend(true);
  }

  /** Tells the page the count so far, at most four times a second. */
  private publishTrend(now = false) {
    const p = this.presence;
    if (!p || p.building || !this.d.onTrend) return;
    const t = this.d.clock.now();
    if (!now && t - this.trendAt < 250) {
      this.trendTimer ??= this.d.clock.setTimeout(() => {
        this.trendTimer = undefined;
        this.publishTrend(true);
      }, 250 - (t - this.trendAt));
      return;
    }
    this.d.clock.clearTimeout(this.trendTimer);
    this.trendTimer = undefined;
    this.trendAt = t;
    const { end } = windowOf(p.key === "last" ? {} : { day: p.key }, this.d.wall());
    p.builder.advance(end);
    this.d.onTrend(p.builder.snapshot());
  }

  private publishMarks(view: View = this.s.view) {
    const { start, end } = windowOf(view, this.d.wall());
    const all: Mark[] = [];
    for (const [day, rec] of this.days) {
      if (dayStart(day) + DAY_MS < start || dayStart(day) > end) continue;
      all.push(...rec.marks);
    }
    const seen = new Set(all.map((m) => `${m.at}|${m.kind}|${m.text}`));
    for (const m of this.liveMarks) if (!seen.has(`${m.at}|${m.kind}|${m.text}`)) all.push(m);
    this.marks = all.filter((m) => m.at >= start && m.at <= end).sort((a, b) => a.at - b.at);
    this.d.onMarks(this.marks);
  }

  /** A line that arrived on the live stream: a mark on the bar if it is one. */
  noteLive(l: ReplayLine) {
    const p = this.presence;
    if (p && p.key === "last" && !p.building) {
      const at = lineAt(l, p.builder.lastAt);
      if (at > p.builder.lastAt) {
        p.builder.feed(l, at);
        this.publishTrend();
      }
    }
    const m = markOf(l);
    if (!m || (l.source === "barre" && this.lookups.repeats(l.event))) return;
    this.liveMarks.push(m);
    if (this.liveMarks.length > MAX_MARKS) this.liveMarks.shift();
    this.publishMarks();
  }

  /** Picks a day for the bar to cover, or the last 24 hours. */
  setView(view: View) {
    const day = view.day && view.day !== dayOf(this.d.wall()) ? view.day : undefined;
    const from = this.s.live ? undefined : this.s.playing ? this.virtual() : this.s.at;
    this.set({ view: { day } });
    void this.cover({ day });
    if (from === undefined) return;
    // Watching a past moment: it goes with the day, at the same time of day (playing stays playing, at the same speed).
    // Otherwise the playhead would be outside the new window and `follow` would take the window back to it.
    const wall = this.d.wall();
    const { start, end } = windowOf({ day }, wall);
    const tod = ((from % DAY_MS) + DAY_MS) % DAY_MS;
    let to = (day ? dayStart(day) : dayStart(dayOf(wall))) + tod;
    if (!day && to > wall) to -= DAY_MS;
    this.seek(Math.max(start, Math.min(end, to)), this.s.playing);
  }

  /** Back to the right end: the page is live again, with the live streams reopened. */
  goLive() {
    this.gen++;
    this.dragging = false;
    this.d.clock.clearTimeout(this.timer);
    this.d.clock.clearTimeout(this.scrubTimer);
    this.d.still(false);
    if (this.s.live) return;
    this.cur = undefined;
    this.d.reset(false);
    this.seeded = false;
    this.stopLive = this.d.startLive();
    this.set({ live: true, playing: false, play: undefined, busy: false, error: undefined, note: undefined, at: this.d.wall(), view: { day: undefined } });
    void this.cover({});
  }

  /** The human is dragging: states change to the moment, nothing travels, nothing plays. */
  scrub(at: number) {
    // Only the playhead moves while the pointer does; the lines are applied when it pauses or lets go.
    this.dragging = true;
    this.gen++;
    this.d.clock.clearTimeout(this.timer);
    this.d.clock.clearTimeout(this.scrubTimer);
    at = Math.min(at, this.d.wall());
    if (this.s.live) {
      this.stopLive?.();
      this.stopLive = undefined;
      this.cur = undefined;
    }
    this.want = false;
    this.set({ live: false, at, playing: false, play: undefined, error: undefined });
    this.scrubTimer = this.d.clock.setTimeout(() => this.go(at, false), SCRUB_PAUSE_MS);
  }

  /** Let go at a moment (or a click, a key, a mark): play on from there. */
  seek(at: number, play = true) {
    this.dragging = false;
    this.d.clock.clearTimeout(this.scrubTimer);
    this.go(at, play);
  }

  private go(at: number, play: boolean) {
    const wall = this.d.wall();
    if (at >= wall - 1000) return this.goLive();
    this.d.clock.clearTimeout(this.timer);
    if (this.s.live) {
      this.stopLive?.();
      this.stopLive = undefined;
      this.cur = undefined;
    }
    const gen = ++this.gen;
    this.want = play;
    this.set({ live: false, at, playing: false, play: undefined, busy: true, error: undefined });
    this.d.still(true);
    void this.apply(gen, at);
  }

  private async apply(gen: number, at: number) {
    const day = dayOf(at);
    let rec: Day;
    try {
      rec = await this.day(day, at);
    } catch (e) {
      if (gen === this.gen) {
        this.d.still(false);
        this.set({ busy: false, error: `the day ${day} couldn't be loaded: ${e instanceof Error ? e.message : String(e)}` });
      }
      return;
    }
    if (gen !== this.gen) return;
    this.publishMarks();
    const k = countUpTo(rec.ats, at);
    // Forward in the same day: only the lines in between. Anything else starts again from the day's first.
    if (!this.cur || this.cur.day !== day || this.cur.n > k) {
      this.d.reset(true);
      this.cur = { day, n: 0 };
    }
    const cur = this.cur;
    while (cur.n < k) {
      const stop = this.d.clock.now() + BUDGET_MS;
      do {
        this.d.line(rec.lines[cur.n], cur.n >= k - FEED_TAIL);
        cur.n++;
      } while (cur.n < k && this.d.clock.now() < stop);
      if (cur.n < k) {
        await new Promise<void>((r) => this.d.clock.setTimeout(r, 0));
        if (gen !== this.gen) return;
      }
    }
    this.d.watch(at);
    this.set({ busy: false, note: rec.note, at });
    if (this.dragging) return;
    this.d.still(false);
    if (this.want) this.play();
  }

  play() {
    if (this.s.live || this.s.playing || !this.cur) return;
    this.d.clock.clearTimeout(this.timer);
    const gen = ++this.gen;
    this.w0 = this.d.clock.now();
    this.a0 = this.s.at;
    this.set({ playing: true, play: { at: this.a0, when: this.w0, speed: this.s.speed } });
    this.tick(gen);
  }

  pause() {
    this.want = false;
    // Live: stop the graph at this moment (a hair back, since `go` takes anything within a second of now for live).
    if (this.s.live) return this.go(this.d.wall() - PAUSE_LIVE_MS, false);
    if (!this.s.playing) return;
    this.gen++;
    this.d.clock.clearTimeout(this.timer);
    this.set({ playing: false, play: undefined, at: this.virtual() });
  }

  setSpeed(speed: Speed) {
    if (this.s.playing) {
      // From where it is now, at the new speed.
      const at = this.a0 + (this.d.clock.now() - this.w0) * this.s.speed;
      this.a0 = at;
      this.w0 = this.d.clock.now();
      this.set({ speed, play: { at: this.a0, when: this.w0, speed } });
      return;
    }
    this.set({ speed });
  }

  /** The moment watched left what the bar covers (playing past midnight): the bar covers where it is. */
  private follow(at: number) {
    const w = windowOf(this.s.view, this.d.wall());
    if (at >= w.start && at <= w.end) return;
    const day = at >= this.d.wall() - DAY_MS ? undefined : dayOf(at);
    this.set({ view: { day } });
    void this.cover({ day });
  }

  private virtual(): number {
    return this.a0 + (this.d.clock.now() - this.w0) * this.s.speed;
  }

  private async tick(gen: number) {
    if (gen !== this.gen) return;
    const wall = this.d.wall();
    let virt = this.virtual();
    if (virt >= wall) return this.goLive();
    const cur = this.cur;
    if (!cur) return;
    let rec = this.days.get(cur.day);
    if (!rec) return;
    for (;;) {
      while (cur.n < rec.lines.length && rec.ats[cur.n] <= virt) this.d.line(rec.lines[cur.n++], true);
      if (cur.n < rec.lines.length) break;
      // The day has no more lines. Today: maybe some came since it was fetched. Another day: on to the next.
      if (cur.day === dayOf(wall)) {
        if (this.d.clock.now() - rec.fetched > TODAY_FRESH_MS) {
          this.set({ busy: true });
          let fresh: Day;
          try {
            fresh = await this.day(cur.day, wall);
          } catch {
            fresh = rec;
            rec.fetched = this.d.clock.now();
          }
          if (gen !== this.gen) return;
          this.set({ busy: false });
          rec = fresh;
          if (cur.n < rec.lines.length) continue;
        }
        break;
      }
      const next = dayOf(dayStart(cur.day) + DAY_MS);
      this.set({ busy: true });
      try {
        rec = await this.day(next, wall);
      } catch (e) {
        if (gen === this.gen) {
          this.gen++;
          this.set({ busy: false, playing: false, play: undefined, error: `the day ${next} couldn't be loaded: ${e instanceof Error ? e.message : String(e)}` });
        }
        return;
      }
      if (gen !== this.gen) return;
      this.set({ busy: false });
      cur.day = next;
      cur.n = 0;
      this.publishMarks();
      virt = this.virtual();
    }
    const nextAt = cur.n < rec.lines.length ? rec.ats[cur.n] : wall;
    virt = this.virtual();
    this.d.watch(virt);
    const now = this.d.clock.now();
    if (now - this.lastUi >= 250) {
      this.lastUi = now;
      this.set({ at: virt, note: rec.note });
      this.follow(virt);
    }
    // Wake for the next line, or in a quarter of a second to move the bar.
    const wait = Math.max(0, Math.min(250, (nextAt - virt) / this.s.speed));
    this.timer = this.d.clock.setTimeout(() => void this.tick(gen), wait);
  }
}
