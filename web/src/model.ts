// What the API gives, and what the views derive from it. Pure: no DOM.

export interface Budget {
  turns?: number | null;
  tokens?: number | null;
  turn_minutes?: number | null;
}

export interface Agent {
  role: string;
  vm: string;
  status: "active" | { blocked: { reason?: string } } | string | Record<string, unknown>;
  turns: number;
  tokens: number;
  in_turn: boolean;
  budget?: Budget | null;
  started?: unknown;
  waiting_for_answer?: string | null;
  /** When (RFC 3339) and why an agent with `status: "parked"` was parked; the why is the policy key. */
  parked_since?: string | null;
  parked_reason?: string | null;
  /** Set while its wake keeps failing (after the third try): since when (RFC 3339) and the last error. Gone when it wakes. */
  wake_failing?: { since?: string | null; error?: string | null } | null;
  /** The name of the host its VM is on; absent from a regisseur that doesn't list hosts. */
  host?: string;
  /** What it waits on the human for: its question, or its pull request for review. */
  waiting_for_human?: { message: string; type: "question" | "ready-for-review" | string } | null;
}

/** What the agent waits on the human for, if anything: the message's id and what kind of ask. */
export function waitOf(a: Agent): { message: string; kind: "question" | "review" } | undefined {
  const w = a.waiting_for_human;
  if (w?.message) return { message: w.message, kind: w.type === "ready-for-review" ? "review" : "question" };
  if (a.waiting_for_answer) return { message: a.waiting_for_answer, kind: "question" };
  return undefined;
}

export interface Ticket {
  ticket: string;
  title?: string;
  state?: string;
  pull_request?: string | null;
  reason?: string | null;
  agents?: Agent[];
  error?: string; // an invalid ticket file
  /** The instance's work repo (what `taskUrl` needs), set from regisseur's `work` when the ticket is fetched. */
  work?: string;
  repo?: string | null;
  role?: string | null;
  /** The ticket's text: `ls` sends it for a ticket that hasn't started (for its page and Edit), `show` for every ticket. */
  text?: string;
  /** Who proposed it, `<role>:<vm>`, if an agent did; regisseur sets it. */
  origin?: string | null;
  /** The ticket that VM was on, when regisseur can find it. */
  origin_ticket?: string | null;
  /** The lead tickets the human attached to it (at most three), recorded by regisseur. */
  followers?: string[];
  /** The tickets it follows: the open ones whose `followers` name it (a lead's own). */
  follows?: string[];
  /** Why a queued ticket isn't starting: every slot is in use, or its instance runs as many agents as it may. */
  waits?: "slots" | "cap";
  /** Finished tickets only (from the event record): when, and what it cost. */
  finished?: string | null;
  turns?: number;
  tokens?: number;
}

/** One host's slots: how many it may run, and how many run (every instance's agents on it). */
export interface HostSlots {
  /** Null when jete sets no limit on that host. */
  max: number | null;
  used: number;
  name?: string;
  /** False when regisseur couldn't ask the host at its last look; its free slots count 0. */
  reachable?: boolean;
  /** barre's viewer on that host, as the web app reads it; only with more than one host. Its lines stop while it is unreachable. */
  barre?: { reachable: boolean; since?: string | null; error?: string | null };
}

export interface TicketList {
  tickets: Ticket[];
  slots?: { max: number | null; used: number; parked?: number; host?: { max: number; used: number }; hosts?: HostSlots[] };
  queue?: string[];
  /** The instance's work repo, `https://github.com/OWNER/REPO`: its tickets' files are `<work>/blob/HEAD/tickets/<id>.md`. */
  work?: string;
  /** What a ticket can be written for: the roles that deliver a pull request, and their repos. */
  choices?: { roles: { role: string; repos: string[]; delivers?: string; /** A name in the role palette, when the instance picked one. */ color?: string | null }[] };
}

export interface Message {
  id: string;
  at?: string;
  from: string;
  to?: string;
  type: string;
  refs?: string[];
  /** The message it answers, as a post to a room names it. */
  re?: string;
  body?: unknown;
  outcome?: string;
  reason?: string;
}

export type Source = "regisseur" | "mime";
export interface ToolState {
  available: boolean;
  error?: string | null;
}

export class ApiError extends Error {
  tool?: string;
  available: boolean;
  constructor(message: string, tool?: string, available = true) {
    super(message);
    this.tool = tool;
    this.available = available;
  }
}

export function agentStatus(a: Agent): { blocked: boolean; reason?: string } {
  if (typeof a.status === "object" && a.status && "blocked" in a.status) {
    const b = (a.status as { blocked?: { reason?: string } }).blocked;
    return { blocked: true, reason: b?.reason };
  }
  return { blocked: a.status === "blocked" };
}

/** Whether the agent is parked, and since when and why, as the API says them. */
export function parkedOf(a: Agent): { since?: string; reason?: string } | undefined {
  if (a.status !== "parked") return undefined;
  return { since: a.parked_since ?? undefined, reason: a.parked_reason ?? undefined };
}

/** Whether the agent's wake keeps failing, since when and why, as the API says them. */
export function wakeFailingOf(a: Agent): { since?: string; error: string } | undefined {
  const w = a.wake_failing;
  if (!w) return undefined;
  return { since: w.since ?? undefined, error: w.error || "unknown error" };
}

const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/**
 * A moment, as the reader wants it: "just now" under a minute, "N min ago" under an hour, then the time
 * of day ("14:03") on the day of `now`, and "Dec 23, 14:03" before it ("Jan 15 2027, 13:21" in another year; UTC). `now` is the moment watched,
 * not necessarily the wall clock. `clock` says the text is a time of day (so it may be followed by "UTC").
 */
export function momentParts(at: string | number, now: number): { text: string; clock: boolean } {
  const t = typeof at === "number" ? at : Date.parse(at);
  if (Number.isNaN(t)) return { text: "", clock: false };
  const ms = now - t;
  // A time to come (a schedule's next run) is always read as a clock time.
  if (ms >= -5_000 && ms < 60_000) return { text: "just now", clock: false };
  if (ms >= 60_000 && ms < 3_600_000) return { text: `${Math.floor(ms / 60_000)} min ago`, clock: false };
  const d = new Date(t).toISOString();
  const hm = d.slice(11, 16);
  if (d.slice(0, 10) === new Date(now).toISOString().slice(0, 10)) return { text: hm, clock: true };
  const year = d.slice(0, 4) === new Date(now).toISOString().slice(0, 4) ? "" : ` ${d.slice(0, 4)}`;
  return { text: `${MONTHS[Number(d.slice(5, 7)) - 1]} ${Number(d.slice(8, 10))}${year}, ${hm}`, clock: true };
}

export function moment(at: string | number, now: number): string {
  return momentParts(at, now).text;
}

/** The full date and time (UTC) of a moment, for its `title`: "2026-12-23 14:03:05 UTC". */
export function fullTime(at: string | number): string {
  const t = typeof at === "number" ? at : Date.parse(at);
  return Number.isNaN(t) ? "" : `${new Date(t).toISOString().slice(0, 19).replace("T", " ")} UTC`;
}

/** "can't wake" beside the agent's state. */
export const CANT_WAKE = "can't wake";

/** "can't wake: <error>, tried every 5 min": the row for the event, in Activity and the Timeline. */
export function wakeFailingText(error?: string): string {
  return `${CANT_WAKE}${error ? `: ${error}` : ""}, tried every 5 min`;
}

/** "woken", or "woken after failing since 12:03" when the event says so. */
export function wokenText(failingSince?: string, clock: (iso: string) => string = (i) => i): string {
  return failingSince ? `woken after failing since ${clock(failingSince)}` : "woken";
}

/** "parked · review", or "parked" when the API gave no reason. */
export function parkedWord(reason?: string | null): string {
  return reason ? `parked · ${reason}` : "parked";
}

export type Attention = "question" | "review" | "blocked" | "active" | "quiet";

/** Hierarchy by what needs the human: a question, then a review, then blocked, then active, then the rest. */
export function attention(t: Ticket): Attention {
  const agents = t.agents ?? [];
  const waits = agents.map(waitOf);
  if (waits.some((w) => w?.kind === "question")) return "question";
  if (waits.some((w) => w?.kind === "review")) return "review";
  if (t.state === "blocked" || agents.some((a) => agentStatus(a).blocked)) return "blocked";
  if (agents.some((a) => a.in_turn) || t.state === "in-flight") return "active";
  return "quiet";
}

const ORDER: Record<Attention, number> = { question: 0, review: 1, blocked: 2, active: 3, quiet: 4 };

export function sortTickets(list: Ticket[]): Ticket[] {
  return [...list].sort((a, b) => ORDER[attention(a)] - ORDER[attention(b)] || a.ticket.localeCompare(b.ticket));
}

/** Where a ticket came from, if an agent proposed it: "proposed by worker:cfb213e9", and the ticket that VM was on if known. */
export function proposedBy(t: Ticket): { by: string; on?: string } | undefined {
  if (!t.origin) return undefined;
  return { by: t.origin, ...(t.origin_ticket ? { on: t.origin_ticket } : {}) };
}

/** The schedule that made a ticket (`origin: schedule:<name>`), if one did. */
export function scheduleOf(t: Pick<Ticket, "origin">): string | undefined {
  const m = /^schedule:(.+)$/.exec(t.origin ?? "");
  return m ? m[1] : undefined;
}

export function isDraft(t: Ticket): boolean {
  return t.state === "draft" && !t.error;
}

export function isFinished(t: Ticket): boolean {
  return t.state === "done" || t.state === "cancelled";
}

/** The endpoints a note to this ticket can go to: none for a finished ticket or one with no agent. */
export function askable(t: Ticket): string[] {
  if (isFinished(t) || t.error) return [];
  return (t.agents ?? []).map((a) => `${a.role}:${a.vm}`);
}

/** A note to the ticket's agent (`to`, when it has several), as the page shows it before the record does. */
export type Ask = (text: string, to?: string) => Promise<void>;

/** The tickets still going, in the order of attention, and the finished ones, newest first. */
export function splitTickets(list: Ticket[]): { open: Ticket[]; finished: Ticket[] } {
  // (drafts are `open` here; the tickets view takes them out with `isDraft`)
  const finished = list.filter(isFinished).sort((a, b) => (b.finished ?? "").localeCompare(a.finished ?? "") || a.ticket.localeCompare(b.ticket));
  return { open: sortTickets(list.filter((t) => !isFinished(t))), finished };
}

/** Only https links are links: what an agent writes is text. */
export function safeUrl(s: unknown): string | undefined {
  if (typeof s !== "string") return undefined;
  try {
    const u = new URL(s);
    return u.protocol === "https:" ? u.href : undefined;
  } catch {
    return undefined;
  }
}

/** The text of a message's body, as text. */
export function bodyText(m: Message): string {
  const b = m.body;
  if (b && typeof b === "object" && typeof (b as { text?: unknown }).text === "string") return (b as { text: string }).text;
  // A system message that says why (`not-ready`, a refusal): the sentence, never the JSON around it.
  if (b && typeof b === "object" && typeof (b as { reason?: unknown }).reason === "string") return (b as { reason: string }).reason;
  if (b === undefined || b === null) return "";
  return JSON.stringify(b, null, 2);
}

export function isRefused(m: Message): boolean {
  return !!m.outcome && m.outcome !== "accepted";
}

/** Questions to the human, direct or in a room, that nothing from the human has answered since. */
export function openQuestions(messages: Message[]): Set<string> {
  const open = new Set<string>();
  for (const m of messages) {
    if (isRefused(m)) continue;
    if (m.type === "question" && m.from !== "human" && (m.to === "human" || m.to?.startsWith("room:"))) open.add(m.id);
    else if (m.type === "answer" && m.from === "human") {
      // An answer closes the questions its refs or `re` name; one that names none, the earlier questions of its recipient (or room).
      const named = [...(m.refs ?? []), ...(m.re ? [m.re] : [])];
      for (const q of messages) if (q.type === "question" && (q.from === m.to || q.to === m.to) && (named.length ? named.includes(q.id) : q.id < m.id)) open.delete(q.id);
    }
  }
  return open;
}

/** Messages in the order they happened, without a message seen twice (a poll and the stream both bring it). */
export function mergeMessages(have: Message[], more: Message[]): Message[] {
  const byId = new Map<string, Message>();
  for (const m of [...have, ...more]) byId.set(m.id, m);
  return [...byId.values()].sort((a, b) => (a.id < b.id ? -1 : a.id > b.id ? 1 : 0));
}

/**
 * The URL of a ticket's file in its instance's work repo, as the messages name it in their refs. Whole,
 * not its ending `/tickets/<id>.md`: two instances' work repos can both have a ticket of that id.
 * None when the work repo isn't known.
 */
export function taskUrl(work: string | undefined, ticketId: string): string | undefined {
  return work ? `${work.replace(/\/+$/, "")}/blob/HEAD/tickets/${ticketId}.md` : undefined;
}

/** Whether a message's refs name `url`. */
export const refsUrl = (refs: unknown, url: string | undefined): boolean => url !== undefined && Array.isArray(refs) && refs.some((r) => r === url);

/** The agent a task from system names in its `to`, when its refs include the URL of the ticket's file in the work repo. */
export function taskAgents(log: Message[], ticketId: string, work?: string): Set<string> {
  const out = new Set<string>();
  const url = taskUrl(work, ticketId);
  for (const m of log) {
    if (m.from === "system" && m.type === "task" && m.to && refsUrl(m.refs, url)) out.add(m.to);
  }
  return out;
}

/** The ticket's endpoints: the agents regisseur lists (mime names one ROLE:VM), and those a task in `log` names (a finished ticket has none listed). */
export function endpoints(ticket: Ticket, ...logs: Message[][]): Set<string> {
  const ends = new Set((ticket.agents ?? []).map((a) => `${a.role}:${a.vm}`));
  for (const log of logs) for (const e of taskAgents(log, ticket.ticket, ticket.work)) ends.add(e);
  return ends;
}

export function related(m: Message, ticket: Ticket, ends: Set<string> = endpoints(ticket)): boolean {
  const reviews = m.type === "propose-review" && refsUrl(m.refs, taskUrl(ticket.work, ticket.ticket));
  return reviews || !!m.refs?.includes(ticket.ticket) || ends.has(m.from) || (!!m.to && ends.has(m.to));
}

/** A `dns` line barre refused: `decision: refuse`, or, from before lookups carried one, an NXDOMAIN (barre never forwards a lookup, so NXDOMAIN is always its refusal). */
export function isDnsRefusal(e: Record<string, unknown>): boolean {
  return e.event === "dns" && (e.decision === "refuse" || (e.decision === undefined && e.answer === "NXDOMAIN"));
}

/** Why barre refused a line; a lookup recorded before reasons existed was a name the rules don't allow. */
export function barreReason(e: Record<string, unknown>): string {
  const r = e.reason ? String(e.reason) : "";
  return r || (isDnsRefusal(e) && e.decision === undefined ? "name not allowed" : "");
}

/**
 * Tells the second line of one refused lookup: a name is asked for twice (A and AAAA), and lines
 * from the same VM, for the same name and reason, within 2 s are one refusal.
 */
export class LookupRefusals {
  private last = new Map<string, number>();
  /** True when `e` repeats a refusal already seen; otherwise remembers it. Not a DNS refusal: false. */
  repeats(e: Record<string, unknown>): boolean {
    if (!isDnsRefusal(e)) return false;
    const at = Date.parse(String(e.at ?? ""));
    const key = `${String(e.vm)}\0${String(e.name)}\0${barreReason(e)}`;
    const before = this.last.get(key);
    if (Number.isNaN(at)) return false;
    if (this.last.size > 500) this.last.clear();
    this.last.set(key, at);
    return before !== undefined && Math.abs(at - before) <= 2000;
  }
}

/** The lines with the repeats of a refused lookup taken out (in the order given, oldest first). */
export function collapseLookups<T extends Record<string, unknown>>(lines: T[]): T[] {
  const seen = new LookupRefusals();
  return lines.filter((l) => !seen.repeats(l));
}

/** What a barre line was headed for: the name barre handed out and its port, else the address (ip:port) and the sni/host the client asked for. */
export function barreTarget(e: Record<string, unknown>): string {
  const str = (v: unknown) => (typeof v === "string" ? v : v == null ? "" : String(v));
  const name = str(e.name);
  if (name) return `${name}${e.port && e.event !== "dns" ? `:${str(e.port)}` : ""}`;
  const asked = str(e.sni) || str(e.host);
  const dest = str(e.dest);
  return [dest, asked && asked !== dest ? `(${asked})` : ""].filter(Boolean).join(" ");
}

/** The refs of a message worth showing: not one that is the link its fields already show (the pull request of a ready-for-review, review or conflict; the review's URL). */
export function visibleRefs(m: { type?: string; body?: unknown; refs?: string[] }): string[] {
  const b = m.body && typeof m.body === "object" && !Array.isArray(m.body) ? (m.body as Record<string, unknown>) : undefined;
  const shown = new Set<string>();
  if (b && (m.type === "ready-for-review" || m.type === "conflict" || m.type === "review")) {
    if (typeof b.pull_request === "string") shown.add(b.pull_request);
    if (m.type === "review" && typeof b.review === "string") shown.add(b.review);
  }
  return (m.refs ?? []).filter((r) => !shown.has(r));
}

const CROCKFORD = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/** When a message was made, from its id (a ULID: 48 bits of milliseconds first); undefined if the id isn't one. */
export function ulidTime(id: string): number | undefined {
  if (!/^[0-9A-HJKMNP-TV-Z]{26}$/i.test(id)) return undefined;
  let ms = 0;
  for (const c of id.slice(0, 10).toUpperCase()) ms = ms * 32 + CROCKFORD.indexOf(c);
  return ms <= 2 ** 48 - 1 && ms > 0 ? ms : undefined;
}

/** "42s", "5m", "3h 20m", "2d 4h": how long something has waited. */
export function formatWait(ms: number): string {
  const s = Math.max(0, Math.floor(ms / 1000));
  if (s < 60) return `${s}s`;
  const m = Math.floor(s / 60);
  if (m < 60) return `${m}m`;
  const h = Math.floor(m / 60);
  if (h < 24) return `${h}h ${m % 60}m`;
  return `${Math.floor(h / 24)}d ${h % 24}h`;
}

export interface Waiting {
  ticket: string;
  title?: string;
  agent: string;
  /** The id of the message it waits on. */
  question: string;
  kind: "question" | "review";
  /** For a review: the pull request. */
  pull_request?: string | null;
  /** Milliseconds since the ask was made, if its id says. */
  waited?: number;
}

/** What waits for the human, questions first, then reviews, the longest wait first. */
export function waiting(list: Ticket[], now: number): Waiting[] {
  const out: Waiting[] = [];
  for (const t of list) {
    if (isFinished(t)) continue;
    for (const a of t.agents ?? []) {
      const w = waitOf(a);
      if (!w) continue;
      const at = ulidTime(w.message);
      out.push({ ticket: t.ticket, title: t.title, agent: `${a.role} ${a.vm}`, question: w.message, kind: w.kind, pull_request: w.kind === "review" ? t.pull_request : undefined, waited: at === undefined ? undefined : Math.max(0, now - at) });
    }
  }
  const rank = (x: Waiting) => (x.kind === "question" ? 0 : 1);
  return out.sort((a, b) => rank(a) - rank(b) || (b.waited ?? -1) - (a.waited ?? -1) || a.ticket.localeCompare(b.ticket));
}

/** One event of a ticket's timeline, as `GET /api/tickets/:id/events` gives it; events from before #84 lack some fields. */
export type TicketEvent = { id?: string; at?: string; event: string } & Record<string, unknown>;

/** The regisseur events that make a milestone of Recent (Graph tab); every other event, and every message, turn, egress line and progress note, is not one. */
export const MILESTONE_EVENTS = ["ticket.state", "agent.spawned", "agent.removed", "agent.parked", "agent.woken"] as const;

/** Ticket states that are a milestone when a ticket enters them. */
const MILESTONE_STATES = new Set(["queued", "in-flight", "review", "done", "merged", "blocked", "closed"]);

/** What a milestone means, as the rail colours it (a `MEANING`): blocked, needs the human, told, or quiet. */
export type MilestoneMeaning = "blocked" | "question" | "told" | "quiet";

/** One line of Recent: what happened to which ticket, and when (ms). */
export interface Milestone {
  key: string;
  at: number;
  ticket: string;
  vm?: string;
  /** What happened, in the Timeline's words ("queued → review"). */
  what: string;
  /** Who and why, as the Timeline's detail line. */
  detail?: string;
  meaning: MilestoneMeaning;
}

/** An event as a milestone, or nothing. `lead` says whether the agent the event names is a lead (the graph knows its roles). */
export function milestoneOf(e: TicketEvent, lead: boolean, index = 0): Milestone | undefined {
  const at = Date.parse(typeof e.at === "string" ? e.at : "");
  if (Number.isNaN(at)) return undefined;
  const ticket = str(e.ticket);
  const vm = str(e.vm);
  let meaning: MilestoneMeaning | undefined;
  switch (e.event) {
    case "ticket.state": {
      const to = str(e.to) ?? "";
      if (MILESTONE_STATES.has(to)) meaning = to === "blocked" ? "blocked" : to === "review" ? "question" : to === "done" || to === "merged" ? "told" : "quiet";
      break;
    }
    case "agent.spawned":
    case "agent.removed":
      // A worker's start is its ticket's move to in flight.
      if (lead) meaning = "quiet";
      break;
    case "agent.parked":
    case "agent.woken":
      meaning = "quiet";
      break;
  }
  const name = ticket ?? vm;
  if (!meaning || !name) return undefined;
  const row = timelineRow(e, index);
  return { key: e.id ?? `${e.at}:${index}:${e.event}`, at, ticket: name, vm, what: row.title, detail: row.detail, meaning };
}

/** The last `limit` milestones up to `until` and not older than a day before it, newest first (the later line first among equal moments). `all` is in the order the lines came. */
export function recentMilestones(all: Milestone[], until: number, limit = 8): Milestone[] {
  return all
    .map((m, i) => ({ m, i }))
    .filter(({ m }) => m.at <= until && m.at > until - 86_400_000)
    .sort((a, b) => b.m.at - a.m.at || b.i - a.i)
    .slice(0, limit)
    .map(({ m }) => m);
}

export interface TimelineRow {
  key: string;
  at?: string;
  kind: "blocked" | "fault" | "told" | "plain";
  /** What happened, in a few words. */
  title: string;
  /** Who and why, or the numbers. */
  detail?: string;
  /** A link, when the event has one (a review's pull request). */
  url?: string;
}

const num = (v: unknown): number | undefined => (typeof v === "number" && Number.isFinite(v) ? v : undefined);
const str = (v: unknown): string | undefined => (typeof v === "string" && v ? v : undefined);

/** "2m 5s", "45s": how long a turn took. */
export function formatSeconds(s: number): string {
  const t = Math.max(0, Math.round(s));
  if (t < 60) return `${t}s`;
  return t % 60 === 0 ? `${t / 60}m` : `${Math.floor(t / 60)}m ${t % 60}s`;
}

/** "1.2k", "950": a count of tokens. */
export function formatTokens(n: number): string {
  return n >= 1_000_000 ? `${(n / 1_000_000).toFixed(1)}M` : n >= 1000 ? `${(n / 1000).toFixed(1)}k` : String(n);
}

/** The words of a turn's tokens: the total, and the split when the event has it (it doesn't before #84). */
export function turnTokens(e: Record<string, unknown>): string | undefined {
  const total = num(e.tokens);
  const split: [string, number][] = [];
  for (const [label, k] of [["in", "tokens_in"], ["out", "tokens_out"], ["cache write", "tokens_cache_write"], ["cache read", "tokens_cache_read"]] as const) {
    const n = num(e[k]);
    if (n !== undefined) split.push([label, n]);
  }
  if (total === undefined && split.length === 0) return undefined;
  const head = total === undefined ? "" : `${formatTokens(total)} tokens`;
  const tail = split.length ? `${head ? " (" : ""}${split.map(([l, n]) => `${formatTokens(n)} ${l}`).join(", ")}${head ? ")" : ""}` : "";
  return head + tail;
}

const TURN_FOR: Record<string, string> = {
  task: "the task",
  answer: "your answer",
  note: "your note",
  review: "a review",
  conflict: "a conflict with main",
  "not-ready": "a check",
  proposed: "a proposal's answer",
};

/** " · a review": what a turn was started on; nothing for events without `for`. */
function turnFor(v: unknown): string {
  if (!Array.isArray(v)) return "";
  const words = v.filter((t): t is string => typeof t === "string").map((t) => TURN_FOR[t] ?? t);
  if (words.length === 0) return "";
  const text = words.length === 1 ? words[0] : `${words.slice(0, -1).join(", ")} and ${words[words.length - 1]}`;
  return ` · ${text}`;
}

/** The split of a turn's tokens ("100 in, 200 out"), when the event has it (it doesn't before #84). */
function tokenSplit(e: Record<string, unknown>): string | undefined {
  const split: string[] = [];
  for (const [label, k] of [["in", "tokens_in"], ["out", "tokens_out"], ["cache write", "tokens_cache_write"], ["cache read", "tokens_cache_read"]] as const) {
    const n = num(e[k]);
    if (n !== undefined) split.push(`${formatTokens(n)} ${label}`);
  }
  return split.length ? split.join(", ") : undefined;
}

/** Who did it, said once: "by you, from the web app". regisseur is the usual actor and isn't named. */
function stateDetail(e: TicketEvent): string | undefined {
  const by = str(e.by);
  const via = str(e.via);
  const why = str(e.why);
  const kind = str(e.kind);
  const parts: string[] = [];
  if (by === "human") {
    parts.push(`by you${via === "viewer" ? ", from the web app" : via ? `, via ${via}` : ""}`);
    if (why && !/by the human/i.test(why)) parts.push(why);
  } else {
    if (by && by !== "regisseur") parts.push(`by ${by}`);
    if (kind) parts.push(`(${kind})`);
    if (why) parts.push(why);
    if (via && via !== "viewer" && via !== "regisseur") parts.push(`via ${via}`);
  }
  return parts.join(" · ") || undefined;
}

/** "#130" for a pull request's URL (or a review's on it), else the URL. */
function prNo(url: string): string {
  const m = /\/pull\/(\d+)(?:[/?#].*)?$/.exec(url);
  return m ? `#${m[1]}` : url;
}

/** An event as a row of the timeline. Nothing is made up for a field the event lacks. A lone turn event is a row of its own; `timelineRows` merges a turn's two. */
export function timelineRow(e: TicketEvent, index = 0, now: number = Date.now()): TimelineRow {
  const key = e.id ?? `${e.at ?? ""}:${index}`;
  const at = str(e.at);
  const row = (kind: TimelineRow["kind"], title: string, detail?: string, url?: string): TimelineRow => ({ key, at, kind, title, detail: detail || undefined, url });
  const vm = str(e.vm);
  switch (e.event) {
    case "ticket.seen":
      return row("plain", "ticket seen");
    case "ticket.state": {
      const to = str(e.to) ?? "?";
      const from = str(e.from);
      const kind = to === "blocked" ? "blocked" : "plain";
      if (!from && to === "draft") return row(kind, "written", stateDetail(e));
      if (from === "draft" && to === "draft") return row(kind, "edited", stateDetail(e));
      if (from === "review" && to === "in-flight" && /reviewed it/i.test(str(e.why) ?? "")) return row(kind, "back to work: a review", stateDetail({ ...e, why: undefined }));
      if (!from) return row(kind, `created as ${to}`, stateDetail(e));
      return row(kind, `${from} → ${to}`, stateDetail(e));
    }
    case "agent.spawned": {
      const b = e.budget && typeof e.budget === "object" ? (e.budget as Record<string, unknown>) : undefined;
      const budget = b
        ? [num(b.turns) !== undefined && `${b.turns} turns`, num(b.tokens) !== undefined && `${formatTokens(b.tokens as number)} tokens`, num(b.turn_minutes) !== undefined && `${b.turn_minutes} min a turn`].filter(Boolean).join(", ")
        : "";
      return row("plain", `${str(e.role) ?? "agent"} started`, [vm, budget && `budget ${budget}`].filter(Boolean).join(" · "));
    }
    case "agent.removed":
      return row("plain", "agent removed", vm);
    case "agent.parked":
      return row("plain", parkedWord(str(e.reason)), vm);
    case "agent.woken":
      return row("plain", wokenText(str(e.failing_since), (i) => moment(i, now)), vm);
    case "agent.wake-failing":
      return row("fault", wakeFailingText(str(e.error)), vm);
    case "parking.skipped":
      return row("plain", "parking skipped", str(e.reason));
    case "turn.started":
    case "turn.ended":
      return timelineRows([e], now)[0];
    case "not-ready": {
      const kind = str(e.kind);
      return row("told", kind === "nudge" ? "told: not ready (nudge)" : kind === "check" ? "told: check failed" : "told: check failed (before kinds)", str(e.reason));
    }
    case "review": {
      const url = safeUrl(e.review);
      const state = str(e.state)?.replace(/_/g, " ");
      return row("plain", `review${url ? ` on ${prNo(url)}` : ""}${state ? ` · ${state}` : ""}`, undefined, url);
    }
    case "review.posted": {
      const verdict = str(e.verdict);
      const words = verdict === "approve" ? "approve" : verdict === "changes" ? "changes requested" : verdict === "comment" ? "comment" : undefined;
      return row("told", `review posted${words ? ` · ${words}` : ""}`, ["by you, as regisseur", e.edited === true && "edited"].filter(Boolean).join(" · "), safeUrl(e.review));
    }
    case "ask.dismissed":
      return row("told", "proposal dismissed", "by you");
    case "conflict": {
      const files = Array.isArray(e.files) ? e.files.filter((f): f is string => typeof f === "string") : [];
      return row("told", "told: conflict with main", files.join(", "));
    }
    case "wait.started":
      return row("plain", `waiting for you · ${str(e.type) === "ready-for-review" ? "review" : str(e.type) ?? "ask"}`, vm);
    case "wait.ended": {
      const why = str(e.why);
      const title = why === "review" ? "your review arrived" : why === "answer" ? "your answer arrived" : "no longer waiting for you";
      return row("plain", title, why === "conflict" || why === "removed" ? why : vm);
    }
    case "branch.updated":
      return row("plain", "branch updated from main", str(e.main)?.slice(0, 12));
    case "error":
      return row("fault", "error", str(e.error));
    case "agent.blocked":
      return row("blocked", `${str(e.role) ?? "agent"} blocked`, [str(e.reason), vm].filter(Boolean).join(" · "));
    case "agent.started":
      return row("plain", `${str(e.role) ?? "agent"} started`, vm);
    case "agent.remove-waiting":
      return row("plain", "waiting to remove the agent", vm);
    case "ticket.discarded":
      return row("plain", "discarded", str(e.why));
    case "ticket.invalid":
      return row("fault", "ticket can't be read", str(e.error));
    case "schedule.ran": {
      const time = fullTime(str(e.time) ?? "");
      return row("plain", `made by schedule ${str(e.schedule) ?? "?"}${time ? ` for ${time.slice(0, 16)} UTC` : ""}`);
    }
    case "nothing-to-do":
      return row("plain", `nothing to do${str(e.text) ? `: ${str(e.text)}` : ""}`);
    case "ticket.waiting-for-host":
      return row("plain", "waiting for a slot", str(e.reason));
    default:
      // An event this page has no words for: its name, without dots and dashes.
      return row("plain", e.event.replace(/[._-]+/g, " "));
  }
}

/** A ticket's events as rows: a turn's start and end are one row, and "ticket seen" is left out. */
export function timelineRows(events: TicketEvent[], now: number = Date.now()): TimelineRow[] {
  const rows: TimelineRow[] = [];
  /** The turns still running: the index of their row, and what they were for. */
  const open = new Map<string, { at: number; why: string }>();
  events.forEach((e, index) => {
    const key = e.id ?? `${e.at ?? ""}:${index}`;
    if (e.event === "ticket.seen") return;
    if (e.event !== "turn.started" && e.event !== "turn.ended") {
      rows.push(timelineRow(e, index, now));
      return;
    }
    const n = num(e.turn);
    const id = `${str(e.vm) ?? ""}|${n ?? ""}`;
    const label = `turn${n === undefined ? "" : ` ${n}`}`;
    if (e.event === "turn.started") {
      // A turn cut short by a regisseur restart is redone as the same turn: its first row ends there.
      const redo = e.redo === true;
      const cut = redo ? open.get(id) : undefined;
      if (cut) rows[cut.at] = { ...rows[cut.at], title: `${label}${cut.why} · cut short, regisseur restarted` };
      const why = `${turnFor(e.for)}${redo ? " · redone" : ""}`;
      rows.push({ key, at: str(e.at), kind: "plain", title: `${label}${why} · running` });
      open.set(id, { at: rows.length - 1, why });
      return;
    }
    const failed = e.failed === true;
    const secs = num(e.seconds);
    const total = num(e.tokens);
    const started = open.get(id);
    open.delete(id);
    const merged: TimelineRow = {
      key: started ? rows[started.at].key : key,
      at: started ? rows[started.at].at : str(e.at),
      kind: failed ? "fault" : "plain",
      title: [`${label}${failed ? " failed" : ""}${started?.why ?? ""}`, secs !== undefined && formatSeconds(secs), total !== undefined && `${formatTokens(total)} tokens`].filter(Boolean).join(" · "),
      detail: tokenSplit(e),
    };
    if (started) rows[started.at] = merged;
    else rows.push(merged);
  });
  return rows;
}

/** What an endpoint is, for a hover and a screen reader: `system` stays what the record says, and this says who it is. */
export function endpointTitle(name?: string): string | undefined {
  return name === "system" ? "system: regisseur, the control plane" : undefined;
}

/** What the header says of regisseur and mime: which are down, in words, and their errors. */
export function health(tools: Record<Source, ToolState>): { down: Source[]; text: string; title?: string } {
  const down = (["regisseur", "mime"] as const).filter((s) => !tools[s].available);
  if (down.length === 0) return { down, text: "regisseur and mime up" };
  const errors = down.map((s) => tools[s].error).filter((e): e is string => !!e);
  return { down, text: `${down.join(" and ")} down`, title: errors.length ? errors.join("; ") : undefined };
}

// ---- Slots, and why a ticket waits ----

/** The slots used and the total, summed over the hosts a regisseur reports (one today, a pool later). Undefined with no host numbers. */
export function slotCount(slots: TicketList["slots"] | undefined): { used: number; total: number } | undefined {
  // A host with no limit adds nothing to the total, so with one the chip reads low: rare, and fine for now.
  const hosts = slots?.hosts ?? (slots?.host ? [slots.host] : []);
  if (hosts.length === 0) return undefined;
  return { used: hosts.reduce((n, h) => n + h.used, 0), total: hosts.reduce((n, h) => n + (h.max ?? 0), 0) };
}

/** What a queued ticket waits for, in words; undefined when regisseur doesn't say. */
export function waitReason(t: Ticket, instance: string, cap: number | null | undefined): string | undefined {
  if (t.state !== "queued") return undefined;
  if (t.waits === "slots") return "waiting for a slot";
  if (t.waits === "cap") return `waiting: ${instance} at its cap${cap ? ` (${cap})` : ""}`;
  return undefined;
}

/** How many things wait for the human in a list of tickets: the questions and reviews of "Waiting for you", and the blocked tickets. */
export function waitingForYou(list: Ticket[]): number {
  const open = list.filter((t) => !isFinished(t) && !t.error);
  return waiting(open, 0).length + open.filter((t) => attention(t) === "blocked").length;
}

/** Per other instance, what waits for the human; the instance on screen has its own page. Zero counts are left out. */
export function pickerCounts(lists: Record<string, Ticket[] | undefined>, current: string): Record<string, number> {
  const out: Record<string, number> = {};
  for (const [name, list] of Object.entries(lists)) {
    if (name === current || !list) continue;
    const n = waitingForYou(list);
    if (n > 0) out[name] = n;
  }
  return out;
}
