import { oneLine } from "./text.ts";
// A replay: a second source of the lines `/api/stream` sends, played with their original
// spacing at a chosen speed, so that what reads them can't tell replay from live. It's turned on
// by the page's URL alone (`?replay=generated` or `?replay=YYYY-MM-DD`, `&speed=N`), has no
// control, and writes nothing: a day's lines are read (`GET /api/history`) or made up
// (scripts/generate-day.ts), and handed to the same handlers `follow` has.

import type { SseEvent, StreamHandlers } from "./sse.ts";

export interface ReplayConfig {
  /** `generated`, or the UTC day to read from the server. */
  day: string;
  speed: number;
  /** For the generated day: how many tickets (to try the page at a scale). */
  tickets?: number;
  /** The UTC hour to start at: the lines before it are applied at once, and the rest played. */
  from?: number;
}

export interface ReplayLine {
  source: "regisseur" | "mime" | "barre";
  id: string;
  event: Record<string, unknown>;
}

export const MAX_SPEED = 100_000;
export const MAX_TICKETS = 1000;

/** `?replay=…&speed=…` as a config; null when it isn't a replay; `error` when it asks for one it can't have. */
export function parseReplay(search: string): ReplayConfig | { error: string } | null {
  const q = new URLSearchParams(search);
  const day = q.get("replay");
  if (day === null) return null;
  if (day !== "generated") {
    const t = /^\d{4}-\d{2}-\d{2}$/.test(day) ? Date.parse(`${day}T00:00:00Z`) : NaN;
    if (Number.isNaN(t) || new Date(t).toISOString().slice(0, 10) !== day) return { error: `replay is "generated" or a day, YYYY-MM-DD, not "${day}"` };
  }
  const raw = q.get("speed");
  const speed = raw === null ? 1 : /^\d+(\.\d+)?$/.test(raw) ? Number(raw) : NaN;
  if (!(speed > 0 && speed <= MAX_SPEED)) return { error: `speed is a number above 0 and up to ${MAX_SPEED}, not "${raw}"` };
  const cfg: ReplayConfig = { day, speed };
  const rawFrom = q.get("from");
  if (rawFrom !== null) {
    const from = /^\d+$/.test(rawFrom) ? Number(rawFrom) : NaN;
    if (!(from >= 0 && from <= 23)) return { error: `from is an hour of the day, 0 to 23, not "${rawFrom}"` };
    cfg.from = from;
  }
  const rawTickets = q.get("tickets");
  if (rawTickets === null || day !== "generated") return cfg;
  const tickets = /^\d+$/.test(rawTickets) ? Number(rawTickets) : NaN;
  if (!(tickets >= 1 && tickets <= MAX_TICKETS)) return { error: `tickets is a number from 1 to ${MAX_TICKETS}, not "${rawTickets}"` };
  return { ...cfg, tickets };
}

function atMs(l: ReplayLine): number | undefined {
  const t = Date.parse(String(l.event.at ?? ""));
  return Number.isNaN(t) ? undefined : t;
}

/** What `/api/stream` sends for one line: its event name is its source, and its id is the cursor after it. */
export function toSseEvents(lines: ReplayLine[]): { at: number; event: SseEvent }[] {
  const cursor = { r: "", m: "" };
  let at = 0;
  return lines.map((l) => {
    at = atMs(l) ?? at;
    let id: string;
    if (l.source === "regisseur") {
      cursor.r = l.id;
      id = `r=${cursor.r};m=${cursor.m}`;
    } else if (l.source === "mime") {
      cursor.m = l.id;
      id = `r=${cursor.r};m=${cursor.m}`;
    } else id = l.id;
    return { at, event: { event: l.source, id, data: JSON.stringify({ source: l.source, id: l.id, event: l.event }) } };
  });
}

export interface Clock {
  now(): number;
  setTimeout(f: () => void, ms: number): unknown;
  clearTimeout(t: unknown): void;
}

const real: Clock = { now: () => performance.now(), setTimeout: (f, ms) => setTimeout(f, ms), clearTimeout: (t) => clearTimeout(t as number) };

/** Hands each event over when its time comes, `speed` times faster than it happened. Returns a stop. */
export function schedule(events: { at: number; event: SseEvent }[], speed: number, emit: (e: SseEvent) => void, clock: Clock = real, done?: () => void): () => void {
  const start = clock.now();
  const first = events[0]?.at ?? 0;
  let i = 0;
  let timer: unknown;
  let stopped = false;
  const tick = () => {
    const elapsed = (clock.now() - start) * speed;
    while (i < events.length && events[i].at - first <= elapsed) emit(events[i++].event);
    if (stopped) return;
    if (i >= events.length) return done?.();
    timer = clock.setTimeout(tick, Math.max(0, (events[i].at - first - elapsed) / speed));
  };
  tick();
  return () => {
    stopped = true;
    clock.clearTimeout(timer);
  };
}

export interface History {
  day: string;
  truncated: boolean;
  cap: number;
  count?: number;
  lines: ReplayLine[];
  barre: { available: boolean; since?: string | null; lines: ReplayLine[]; note?: string };
}

/** The lines of a replay: the server's day, or the generated one (loaded only when asked for). */
export async function load(cfg: ReplayConfig, fetchFn: typeof fetch = fetch, signal?: AbortSignal): Promise<{ lines: ReplayLine[]; note?: string }> {
  if (cfg.day === "generated") {
    const { generateDay } = await import("../scripts/generate-day.ts");
    return { lines: generateDay({ tickets: cfg.tickets }) };
  }
  const r = await fetchFn(`/api/history?day=${cfg.day}`, { headers: { Accept: "application/json" }, cache: "no-store", signal });
  const body = (await r.json().catch(() => ({}))) as Partial<History> & { error?: string };
  if (!r.ok) throw new Error(body.error ?? `HTTP ${r.status}`);
  const h = body as History;
  const lines = [...h.lines];
  // barre's refusals, in among the rest by time (after the others at a tie).
  const extra = h.barre?.lines ?? [];
  if (extra.length) {
    const at = (l: ReplayLine) => atMs(l) ?? 0;
    lines.push(...extra);
    lines.sort((a, b) => at(a) - at(b));
  }
  const notes: string[] = [];
  if (h.truncated) notes.push(`the day has more than ${h.cap} lines: this is its first ${h.count ?? h.lines.length}`);
  if (!h.barre?.available) notes.push("barre didn't answer: no refused connections");
  else if (h.barre.since) {
    const ms = Date.parse(h.barre.since);
    notes.push(`barre's refusals are only those since ${Number.isNaN(ms) ? h.barre.since : `${new Date(ms).toISOString().slice(0, 19).replace("T", " ")} UTC`}`);
  }
  return { lines, note: notes.join("; ") || undefined };
}

export interface ReplayHandlers extends StreamHandlers {
  /** What to tell the person watching about this day. */
  onNote?(note: string | undefined): void;
}

/** The replay in place of `follow`: the same handlers, and a stop. */
export function playReplay(cfg: ReplayConfig, h: ReplayHandlers, fetchFn: typeof fetch = fetch, clock: Clock = real): () => void {
  const abort = new AbortController();
  let stop = () => {};
  load(cfg, fetchFn, abort.signal).then(
    ({ lines, note }) => {
      if (abort.signal.aborted) return;
      h.onNote?.(note);
      h.onConnection(true);
      for (const source of ["regisseur", "mime"]) h.onEvent({ event: "status", data: JSON.stringify({ source, available: true, error: null }) });
      // From an hour: what came before is applied at once, as if the page had been open all day.
      let events = toSseEvents(lines);
      if (cfg.from !== undefined) {
        const cut = Date.parse(`${cfg.day === "generated" ? "2026-01-15" : cfg.day}T00:00:00Z`) + cfg.from * 3600_000;
        const early = events.filter((e) => e.at < cut);
        events = events.filter((e) => e.at >= cut);
        // In chunks, a task each, so the page can draw and answer in between.
        const CHUNK = 500;
        const go = (from: number) => {
          if (abort.signal.aborted) return;
          for (const e of early.slice(from, from + CHUNK)) h.onEvent(e.event);
          if (from + CHUNK < early.length) clock.setTimeout(() => go(from + CHUNK), 0);
          else stop = schedule(events, cfg.speed, h.onEvent, clock);
        };
        go(0);
        return;
      }
      stop = schedule(events, cfg.speed, h.onEvent, clock);
    },
    (e) => {
      if (!abort.signal.aborted) h.onConnection(false, `the day couldn't be loaded: ${e instanceof Error ? e.message : String(e)}`);
    },
  );
  return () => {
    abort.abort();
    stop();
  };
}

/** The replay's banner: one line, "Replay · 2026-12-11 · 600×", then its own note shortened. */
export function replayBanner(cfg: ReplayConfig, note?: string): string {
  const parts = ["Replay", cfg.day === "generated" ? "a made-up day" : cfg.day, `${cfg.speed}×`];
  return parts.join(" · ") + (note ? ` · ${oneLine(note)}` : "");
}
