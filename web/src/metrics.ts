// The dashboard's numbers as the server gives them (GET /api/metrics), and
// what the page derives from them. Pure: no DOM.

import { isFinished, type Ticket, type TicketList } from "./model.ts";

export type Range = "1d" | "7d" | "30d";
export const RANGES: Range[] = ["1d", "7d", "30d"];
export const DEFAULT_RANGE: Range = "7d";

export interface Section {
  needs: string[];
  /** False when a tool it needs has never been read: the numbers are absent. */
  available: boolean;
  unavailable: string[];
}

export interface CycleRow {
  ticket: string;
  done_at: string;
  start_basis: "seen" | "in-flight" | "none";
  cycle_s: number | null;
  agent_s: number;
  human_s: number;
  other_s: number | null;
}

export interface UsageDay {
  day: string;
  turns: number;
  tokens: number;
  agent_seconds: number;
  tokens_in: number;
  tokens_out: number;
  tokens_cache_write: number;
  tokens_cache_read: number;
  budget_turns: number;
  budget_tokens: number;
  agents_without_budget: number;
}

export interface UsageTicket {
  ticket: string;
  turns: number;
  tokens: number;
  turns_total: number;
  tokens_total: number;
  budget_turns: number | null;
  budget_tokens: number | null;
  state: string | null;
}

export interface SourceStatus {
  loaded: boolean;
  available: boolean;
  error: string | null;
}

export interface Metrics {
  range: Range;
  days: string[];
  from: string;
  now: string;
  sources: { regisseur: SourceStatus; mime: SourceStatus };
  post84_since: string | null;
  range_has_pre84_events: boolean;
  interrupted_turns: number;
  throughput: Section & { per_day?: { day: string; done: number }[]; total?: number };
  cycle: Section & { tickets?: CycleRow[]; median_cycle_s?: number | null; with_cycle?: number; without_start?: number; start_in_flight?: number };
  usage: Section & {
    per_day?: UsageDay[];
    per_ticket?: UsageTicket[];
    totals?: { turns: number; tokens: number; tokens_in: number; tokens_out: number; tokens_cache_write: number; tokens_cache_read: number };
    gaps?: { turns_without_split: number; turns_without_tokens: number; agent_days_without_budget: number };
  };
  blocked: Section & { by_kind?: Record<string, number>; per_day?: { day: string; blocks: number }[] };
  problems: Section & { list?: Problem[] };
  failed_ready: Section & { per_day?: { day: string; check: number; nudge: number; accepted: number }[]; check_before_kind?: number };
  refusals: {
    mime: Section & { per_day?: { day: string; refused: number }[]; by_reason?: { reason: string; count: number }[]; total?: number };
    barre: Partial<Section> & { total?: number; per_day?: { day: string; refused: number }[]; error?: string };
  };
}

/** "45s", "12m", "3h 05m", "2d 4h": a duration in seconds. */
export function duration(s: number | null | undefined): string {
  if (s === null || s === undefined || !Number.isFinite(s)) return "unknown";
  s = Math.max(0, Math.round(s));
  if (s < 60) return `${s}s`;
  const m = Math.floor(s / 60);
  if (m < 60) return `${m}m`;
  const h = Math.floor(m / 60);
  if (h < 24) return `${h}h ${String(m % 60).padStart(2, "0")}m`;
  return `${Math.floor(h / 24)}d ${h % 24}h`;
}

/** 950, 12.3k, 4.56M. */
export function compact(n: number | null | undefined): string {
  if (n === null || n === undefined) return "unknown";
  if (Math.abs(n) < 1000) return String(n);
  if (Math.abs(n) < 1e6) return `${(n / 1e3).toFixed(n < 1e4 ? 2 : 1).replace(/\.?0+$/, "")}k`;
  return `${(n / 1e6).toFixed(n < 1e7 ? 2 : 1).replace(/\.?0+$/, "")}M`;
}

/** "2026-11-27" as "11-27". */
export function shortDay(d: string): string {
  return d.slice(5);
}

/** How much of a budget is spent, 0 to more than 1; undefined if there is no budget to say. */
export function fraction(used: number, budget: number | null | undefined): number | undefined {
  return budget ? used / budget : undefined;
}

/** What each `kind` of block means, in words (regisseur's kinds). */
export const BLOCK_KINDS: Record<string, string> = {
  "budget-turns": "turn budget spent",
  "budget-tokens": "token budget spent",
  "turn-timeout": "a turn took too long",
  "turn-failed": "a turn failed",
  "no-progress": "no progress",
  "vm-gone": "its VM is gone",
  "spawn-failed": "its VM didn't start",
  other: "another reason",
  unknown: "no kind recorded (before the kinds were added)",
};

export function blockKind(k: string): string {
  return BLOCK_KINDS[k] ?? k;
}

/** The blocked reasons as rows, the most common first. */
export function blockedRows(by: Record<string, number> | undefined): { kind: string; label: string; count: number }[] {
  return Object.entries(by ?? {})
    .map(([kind, count]) => ({ kind, label: blockKind(kind), count }))
    .sort((a, b) => b.count - a.count || a.kind.localeCompare(b.kind));
}

/** A cycle row in hours, for a stacked bar. A ticket with no start has no bar. */
export function cycleBars(rows: CycleRow[] | undefined): { ticket: string; agent: number; human: number; other: number }[] {
  return (rows ?? [])
    .filter((r) => r.cycle_s !== null && r.other_s !== null)
    .map((r) => ({ ticket: r.ticket, agent: r.agent_s / 3600, human: r.human_s / 3600, other: (r.other_s as number) / 3600 }));
}

/** Where the cycle time went, as shares of the sum of the tickets': agent, human, the rest. */
export function cycleShares(rows: CycleRow[] | undefined): { agent: number; human: number; other: number } | undefined {
  const bars = (rows ?? []).filter((r) => r.cycle_s !== null && r.other_s !== null);
  const total = bars.reduce((n, r) => n + (r.cycle_s as number), 0);
  if (!total) return undefined;
  const sum = (f: (r: CycleRow) => number) => bars.reduce((n, r) => n + f(r), 0) / total;
  return { agent: sum((r) => r.agent_s), human: sum((r) => r.human_s), other: sum((r) => r.other_s as number) };
}

/** The line of a per-ticket chart: how much of its budget a ticket used, in per cent; unknown budget has none. */
export function budgetRows(rows: UsageTicket[] | undefined): { ticket: string; tokens: number | undefined; turns: number | undefined; known: boolean }[] {
  return (rows ?? [])
    .map((r) => {
      const tokens = fraction(r.tokens_total, r.budget_tokens);
      const turns = fraction(r.turns_total, r.budget_turns);
      return {
        ticket: r.ticket,
        tokens: tokens === undefined ? undefined : Math.round(tokens * 100),
        turns: turns === undefined ? undefined : Math.round(turns * 100),
        known: tokens !== undefined || turns !== undefined,
      };
    })
    .sort((a, b) => Math.max(b.tokens ?? -1, b.turns ?? -1) - Math.max(a.tokens ?? -1, a.turns ?? -1) || a.ticket.localeCompare(b.ticket));
}

/** Whether a section has numbers to draw. */
export function ready(s: Section | undefined): boolean {
  return !!s && s.available;
}

/** The sections with no numbers, grouped by the tools they wait for. */
export function unavailable(m: Metrics): { tools: string[]; titles: string[] }[] {
  const all: [string, Section][] = [
    ["Throughput", m.throughput],
    ["Cycle time", m.cycle],
    ["Tokens and turns", m.usage],
    ["Blocked reasons", m.blocked],
    ["Failed ready-for-review", m.failed_ready],
    ["mime's refusals", m.refusals.mime],
  ];
  const groups = new Map<string, { tools: string[]; titles: string[] }>();
  for (const [title, s] of all) {
    if (s.available) continue;
    const key = s.unavailable.join();
    const g = groups.get(key) ?? { tools: s.unavailable, titles: [] };
    g.titles.push(title);
    groups.set(key, g);
  }
  return [...groups.values()];
}

/** What can't be computed for this range, in words: shown on the page, not guessed. */
export function gaps(m: Metrics): string[] {
  const out: string[] = [];
  const since = m.post84_since;
  if (m.range_has_pre84_events) {
    out.push(
      since
        ? `Before ${since.slice(0, 16).replace("T", " ")} UTC regisseur's record lacks fields the dashboard uses (the start of a ticket, budgets, the kind of a block, the token split); what depends on them is marked below.`
        : "regisseur's record has no event with the newer fields yet (the start of a ticket, budgets, the kind of a block, the token split); what depends on them is marked below.",
    );
  }
  const c = m.cycle;
  if (c.available) {
    if (c.without_start) out.push(`${c.without_start} finished ${c.without_start === 1 ? "ticket has" : "tickets have"} no start in the record: their cycle time isn't computed.`);
    if (c.start_in_flight) out.push(`${c.start_in_flight} cycle ${c.start_in_flight === 1 ? "time starts" : "times start"} when the ticket went in-flight, because the record has no first sighting: time in the queue isn't counted.`);
  }
  const g = m.usage.gaps;
  if (m.usage.available && g) {
    if (g.turns_without_split) out.push(`${g.turns_without_split} ${g.turns_without_split === 1 ? "turn has" : "turns have"} a token total but no split into input, output and cache: the split counts only the turns that have one.`);
    if (g.turns_without_tokens) out.push(`${g.turns_without_tokens} ${g.turns_without_tokens === 1 ? "turn reports" : "turns report"} no tokens (the harness gave none, as for a failed turn): spend is under-counted.`);
    if (g.agent_days_without_budget) out.push(`${g.agent_days_without_budget} agent-${g.agent_days_without_budget === 1 ? "day has" : "days have"} no budget recorded (before the budget was added to the record): no limit is drawn for ${g.agent_days_without_budget === 1 ? "it" : "them"}.`);
  }
  const unknown = m.blocked.by_kind?.unknown;
  if (m.blocked.available && unknown) out.push(`${unknown} ${unknown === 1 ? "block has" : "blocks have"} no kind, from before kinds were recorded: shown as "no kind recorded".`);
  const before = m.failed_ready.check_before_kind;
  if (m.failed_ready.available && m.range_has_pre84_events) {
    out.push(`Failed ready-for-review from before the kinds existed${before ? ` (${before} here)` : ""} are counted as checks: only the check wrote an event then, so nudges before that aren't known.`);
  }
  if (m.interrupted_turns) out.push(`${m.interrupted_turns} ${m.interrupted_turns === 1 ? "turn was" : "turns were"} cut short by a restart (started, never ended): counted as zero agent time. (Over the last 30 days.)`);
  return out;
}

// ---- Now ----

export interface NowSummary {
  agents: number;
  inTurn: number;
  parked: number;
  slots: { used: number; max: number | null; parked?: number; host?: { max: number; used: number } } | undefined;
  queue: string[];
  review: Ticket[];
  blocked: { ticket: string; title?: string; reason: string }[];
}

/** The live part of the dashboard, from regisseur's `ls`. */
export function nowSummary(list: TicketList | undefined): NowSummary {
  const open = (list?.tickets ?? []).filter((t) => !isFinished(t) && !t.error);
  const agents = open.flatMap((t) => t.agents ?? []);
  const blocked = open
    .filter((t) => t.state === "blocked" || (t.agents ?? []).some((a) => typeof a.status === "object" && a.status && "blocked" in a.status))
    .map((t) => {
      const fromAgent = (t.agents ?? [])
        .map((a) => (typeof a.status === "object" && a.status && "blocked" in a.status ? (a.status as { blocked?: { reason?: string } }).blocked?.reason : undefined))
        .find(Boolean);
      return { ticket: t.ticket, title: t.title, reason: t.reason || fromAgent || "no reason given" };
    })
    .sort((a, b) => a.ticket.localeCompare(b.ticket));
  return {
    agents: agents.length,
    inTurn: agents.filter((a) => a.in_turn).length,
    parked: agents.filter((a) => a.status === "parked").length,
    slots: list?.slots,
    queue: list?.queue ?? [],
    review: open.filter((t) => t.state === "review").sort((a, b) => a.ticket.localeCompare(b.ticket)),
    blocked,
  };
}

/** One host's line on the Agents card. */
export interface HostLine {
  name: string;
  used: number;
  max: number | null;
  reachable: boolean;
  /** When barre's viewer there became unreachable, if the web app knows. */
  since?: string;
}

/**
 * A line per host of the pool: with more than one, its name, used of max and whether it can be reached (regisseur's
 * look and the web app's, which reads that host's barre). With one host, none: the card is as it was.
 */
export function hostLines(slots: TicketList["slots"] | undefined): HostLine[] {
  const hosts = slots?.hosts ?? [];
  if (hosts.length < 2) return [];
  return hosts.map((h, i) => ({
    name: h.name ?? `host ${i + 1}`,
    used: h.used,
    max: h.max,
    reachable: h.reachable !== false && h.barre?.reachable !== false,
    since: h.barre?.reachable === false && h.barre.since ? h.barre.since : undefined,
  }));
}

/** What a host's line says: "host-b: 1 of 2 slots, reachable", or "unreachable since 2026-12-25 10:02 UTC". */
export function hostText(h: HostLine): string {
  const slots = `${h.used} of ${h.max ?? "any number"} slots`;
  if (h.reachable) return `${h.name}: ${slots}, reachable`;
  return `${h.name}: ${slots}, unreachable${h.since ? ` since ${utc(h.since)}` : ""}`;
}

// ---- Wording and scales ----

/** "1 turn", "2 turns": a count with its noun, singular for exactly one. */
export function plural(n: number, one: string, many = `${one}s`): string {
  return `${n.toLocaleString("en-US")} ${n === 1 ? one : many}`;
}

/** A pull request URL as "#85"; anything else as it was given. */
export function prLabel(url: string): string {
  const m = /\/pull\/(\d+)(?:[/?#].*)?$/.exec(url);
  return m ? `#${m[1]}` : url;
}

/** A time as the page shows every time: UTC, "2026-11-29 14:56 UTC" (with seconds if asked). */
export function utc(iso: string | null | undefined, seconds = false): string {
  if (!iso) return "";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return "";
  return `${d.toISOString().slice(0, seconds ? 19 : 16).replace("T", " ")} UTC`;
}

/** The first `n` words' worth of a long text: cut at `max` characters with an ellipsis. */
export function shorten(s: string, max = 60): string {
  const one = s.replace(/\s+/g, " ").trim();
  return one.length <= max ? one : `${one.slice(0, max - 1).trimEnd()}…`;
}

/**
 * A refusal reason by what differs. A schema error ("body doesn't match the schema of T: at /: "f" is a
 * required property; at /: Additional properties are not allowed ('c' was unexpected)") becomes
 * "T: missing f; unexpected c"; any other text is just cut short.
 */
export function compactReason(reason: string, max = 70): string {
  const m = /^body doesn't match the schema of ([^:]+): ([\s\S]*)$/.exec(reason.trim());
  if (!m) return shorten(reason, max);
  const parts = m[2].split(/;\s*/).map((p) => p.replace(/^at \S+?:\s*/, "").trim()).filter(Boolean).map((p) => {
    const req = /^"([^"]+)" is a required property/.exec(p);
    if (req) return `missing ${req[1]}`;
    const extra = /^Additional properties are not allowed \((.*?) (?:was|were) unexpected\)/.exec(p);
    if (extra) return `unexpected ${extra[1].replace(/'/g, "").replace(/,\s*/g, ", ")}`;
    return p;
  });
  return shorten(`${m[1]}: ${parts.join("; ")}`, max);
}

/** The top few reasons, short, with counts: "reason (3); other (1)". The full text is in the table. */
export function topReasons(rows: { reason: string; count: number }[] | undefined, n = 3, max = 70): string {
  return (rows ?? []).slice(0, n).map((r) => `${compactReason(r.reason, max)} (${r.count})`).join("; ");
}

/** Round axis ticks (1, 2, 5 times a power of ten) from 0 up to the first one past `top`. */
export function niceTicks(top: number, count = 4): number[] {
  const raw = Math.max(top, 1e-9) / count;
  const mag = 10 ** Math.floor(Math.log10(raw));
  const step = [1, 2, 5, 10].map((f) => f * mag).find((s) => s >= raw) as number;
  const out: number[] = [];
  for (let i = 0; i * step < top + step * 0.999 && out.length < 12; i++) {
    out.push(Math.round(i * step * 1e9) / 1e9);
    if (i * step >= top) break;
  }
  return out;
}

/** The ticks of a per-day axis, from the bars alone (a limit mark doesn't stretch it): the largest total, rounded up. */
export function dayAxisTicks(rows: Record<string, number | string | undefined>[], keys: string[]): number[] {
  const top = Math.max(1, ...rows.map((r) => keys.reduce((n, k) => n + (typeof r[k] === "number" ? (r[k] as number) : 0), 0)));
  return niceTicks(top);
}

/** The end of a per-ticket budget axis: the 100% line is always in it, and so is any bar past it. */
export function budgetAxisMax(values: (number | undefined)[], budget = 100): number {
  const top = Math.max(budget, ...values.filter((v): v is number => v !== undefined));
  return Math.ceil(top / 10) * 10;
}

/**
 * The end of the cycle-time axis in hours, so one long ticket doesn't flatten the rest: 1.25 times
 * the 80th percentile of the totals, rounded up to a whole hour (at least 1). Undefined when nothing
 * is longer than that, so the axis fits its bars.
 */
export function cycleAxisCap(bars: { agent: number; human: number; other: number }[]): number | undefined {
  const totals = bars.map((b) => b.agent + b.human + b.other).sort((a, b) => a - b);
  if (totals.length < 4) return undefined;
  const p80 = totals[Math.min(totals.length - 1, Math.floor(totals.length * 0.8))];
  const cap = Math.max(1, Math.ceil(p80 * 1.25));
  return totals[totals.length - 1] > cap ? cap : undefined;
}

/** Text with `code` spans, split into [text, isCode] parts (so no literal backticks reach the page). */
export function codeSpans(s: string): [string, boolean][] {
  return s.split("`").map((t, i): [string, boolean] => [t, i % 2 === 1]).filter(([t]) => t !== "");
}

// ---- The dashboard's four questions ----

/** Where the cycle time went, in whole per cents that add up to 100 (largest remainder). */
export function timeShares(rows: CycleRow[] | undefined): { agent: number; human: number; other: number } | undefined {
  const s = cycleShares(rows);
  if (!s) return undefined;
  const keys = ["agent", "human", "other"] as const;
  const raw = keys.map((k) => s[k] * 100);
  const out = raw.map(Math.floor);
  let left = 100 - out.reduce((a, b) => a + b, 0);
  raw
    .map((v, i) => [v - Math.floor(v), i] as const)
    .sort((a, b) => b[0] - a[0] || a[1] - b[1])
    .forEach(([, i]) => {
      if (left-- > 0) out[i]++;
    });
  return { agent: out[0], human: out[1], other: out[2] };
}

/** Tickets that used half or more of a budget: the larger of the two, with which budget. Most used first. */
export function closeToBudget(rows: UsageTicket[] | undefined, at = 50): { ticket: string; percent: number; budget: "tokens" | "turns" }[] {
  const out: { ticket: string; percent: number; budget: "tokens" | "turns" }[] = [];
  for (const r of budgetRows(rows)) {
    const t = r.tokens ?? -1;
    const n = r.turns ?? -1;
    const percent = Math.max(t, n);
    if (percent >= at) out.push({ ticket: r.ticket, percent, budget: t >= n ? "tokens" : "turns" });
  }
  return out;
}

/** One thing that went wrong. `ticket` is null when the record doesn't say. */
export interface Problem {
  kind: "block" | "failed-ready" | "mime-refused" | "barre-refused";
  reason: string;
  ticket: string | null;
  day: string;
}

export interface ProblemDay {
  day: string;
  label?: string;
  blocks: number;
  failed: number;
  mime: number;
  barre: number;
}

/** Problems per day, four kinds. */
export function problemDays(m: Metrics): ProblemDay[] {
  const days = new Map<string, ProblemDay>();
  const at = (day: string) => {
    let d = days.get(day);
    if (!d) days.set(day, (d = { day, blocks: 0, failed: 0, mime: 0, barre: 0 }));
    return d;
  };
  for (const day of m.days ?? []) at(day);
  for (const d of m.failed_ready.per_day ?? []) at(d.day).failed += d.check + d.nudge;
  for (const d of m.refusals.mime.per_day ?? []) at(d.day).mime += d.refused;
  for (const d of m.refusals.barre.per_day ?? []) at(d.day).barre += d.refused;
  for (const d of m.blocked.per_day ?? []) at(d.day).blocks += d.blocks;
  return [...days.values()].sort((a, b) => a.day.localeCompare(b.day));
}

/** How many problems the range holds. */
export function problemTotal(rows: ProblemDay[]): number {
  return rows.reduce((n, d) => n + d.blocks + d.failed + d.mime + d.barre, 0);
}

/** The Now cards: two by two from the smallest width, four across on a wide one. */
export const NOW_GRID = "grid grid-cols-2 gap-3 lg:grid-cols-4";
