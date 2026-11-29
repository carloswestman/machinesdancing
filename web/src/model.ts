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
}

export interface Ticket {
  ticket: string;
  title?: string;
  state?: string;
  pull_request?: string | null;
  reason?: string | null;
  agents?: Agent[];
  error?: string; // an invalid ticket file
  /** Finished tickets only (from the event record): when, and what it cost. */
  finished?: string | null;
  turns?: number;
  tokens?: number;
}

export interface TicketList {
  tickets: Ticket[];
  slots?: { max: number | null; used: number };
  queue?: string[];
}

export interface Message {
  id: string;
  at?: string;
  from: string;
  to?: string;
  type: string;
  refs?: string[];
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

export type Attention = "question" | "blocked" | "active" | "quiet";

/** Hierarchy by what needs the human: a question, then blocked, then active, then the rest. */
export function attention(t: Ticket): Attention {
  const agents = t.agents ?? [];
  if (agents.some((a) => a.waiting_for_answer)) return "question";
  if (t.state === "blocked" || agents.some((a) => agentStatus(a).blocked)) return "blocked";
  if (agents.some((a) => a.in_turn) || t.state === "in-flight") return "active";
  return "quiet";
}

const ORDER: Record<Attention, number> = { question: 0, blocked: 1, active: 2, quiet: 3 };

export function sortTickets(list: Ticket[]): Ticket[] {
  return [...list].sort((a, b) => ORDER[attention(a)] - ORDER[attention(b)] || a.ticket.localeCompare(b.ticket));
}

export function isFinished(t: Ticket): boolean {
  return t.state === "done" || t.state === "cancelled";
}

/** The tickets still going, in the order of attention, and the finished ones, newest first. */
export function splitTickets(list: Ticket[]): { open: Ticket[]; finished: Ticket[] } {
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
  if (b === undefined || b === null) return "";
  return JSON.stringify(b, null, 2);
}

export function isRefused(m: Message): boolean {
  return !!m.outcome && m.outcome !== "accepted";
}

/** Questions to the human that nothing from the human has answered since. */
export function openQuestions(messages: Message[]): Set<string> {
  const open = new Set<string>();
  for (const m of messages) {
    if (isRefused(m)) continue;
    if (m.type === "question" && m.to === "human") open.add(m.id);
    else if (m.type === "answer" && m.from === "human") {
      // An answer closes the questions its refs name; one with no refs, the earlier questions of its recipient.
      const refs = m.refs ?? [];
      for (const q of messages) if (q.type === "question" && q.from === m.to && (refs.length ? refs.includes(q.id) : q.id < m.id)) open.delete(q.id);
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

/** The agent a task from system names in its `to`, when its refs include a URL ending in /tickets/<id>.md. */
export function taskAgents(log: Message[], ticketId: string): Set<string> {
  const out = new Set<string>();
  for (const m of log) {
    if (m.from === "system" && m.type === "task" && m.to && m.refs?.some((r) => typeof r === "string" && r.endsWith(`/tickets/${ticketId}.md`))) out.add(m.to);
  }
  return out;
}

/** The ticket's endpoints: the agents regisseur lists (mime names one ROLE:VM), and those a task in `log` names (a finished ticket has none listed). */
export function endpoints(ticket: Ticket, ...logs: Message[][]): Set<string> {
  const ends = new Set((ticket.agents ?? []).map((a) => `${a.role}:${a.vm}`));
  for (const log of logs) for (const e of taskAgents(log, ticket.ticket)) ends.add(e);
  return ends;
}

export function related(m: Message, ticket: Ticket, ends: Set<string> = endpoints(ticket)): boolean {
  return !!m.refs?.includes(ticket.ticket) || ends.has(m.from) || (!!m.to && ends.has(m.to));
}

export interface FeedItem {
  key: string;
  source: Source;
  at?: string;
  text: string;
  kind: "refused" | "human" | "blocked" | "fault" | "told" | "plain";
  ticket?: string;
}

/** One line of the live feed from a stream event. */
export function feedItem(source: Source, id: string | null, e: Record<string, unknown>): FeedItem {
  const s = (v: unknown) => (typeof v === "string" ? v : v == null ? "" : JSON.stringify(v));
  const key = `${source}:${id ?? Math.random()}`;
  if (source === "mime") {
    const refused = typeof e.outcome === "string" && e.outcome !== "accepted";
    const text = `${s(e.from)} → ${s(e.to)}: ${s(e.type)}${refused ? ` refused${e.reason ? `: ${s(e.reason)}` : ""}` : ""}`;
    return { key, source, at: s(e.at) || undefined, text, kind: refused ? "refused" : e.to === "human" && e.type === "question" ? "human" : "plain" };
  }
  const name = s(e.event);
  const bits: string[] = [];
  if (name === "ticket.state") bits.push(`${s(e.from)} → ${s(e.to)}`, s(e.why ?? e.by));
  else if (name === "turn.ended") bits.push(`turn ${s(e.turn)}`, e.failed ? "failed" : "ok", `${s(e.tokens)} tokens`, `${s(e.seconds)}s`);
  else if (name === "turn.started") bits.push(`turn ${s(e.turn)}`);
  else for (const k of ["reason", "error", "review", "state", "role"]) if (e[k] != null) bits.push(s(e[k]));
  const blocked = name === "agent.blocked" || (name === "ticket.state" && e.to === "blocked");
  return {
    key,
    source,
    at: s(e.at) || undefined,
    text: [name, s(e.ticket), ...bits].filter(Boolean).join(" · "),
    kind: blocked ? "blocked" : name === "error" ? "fault" : name === "not-ready" || name === "conflict" ? "told" : "plain",
    ticket: s(e.ticket) || undefined,
  };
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
  question: string;
  /** Milliseconds since the question was asked, if its id says. */
  waited?: number;
}

/** The questions waiting for the human, the longest wait first. */
export function waiting(list: Ticket[], now: number): Waiting[] {
  const out: Waiting[] = [];
  for (const t of list) {
    if (isFinished(t)) continue;
    for (const a of t.agents ?? []) {
      if (!a.waiting_for_answer) continue;
      const at = ulidTime(a.waiting_for_answer);
      out.push({ ticket: t.ticket, title: t.title, agent: `${a.role} ${a.vm}`, question: a.waiting_for_answer, waited: at === undefined ? undefined : Math.max(0, now - at) });
    }
  }
  return out.sort((a, b) => (b.waited ?? -1) - (a.waited ?? -1) || a.ticket.localeCompare(b.ticket));
}
