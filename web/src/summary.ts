// What the Graph tab's summary says, as plain functions: what an agent is doing now, its last
// events, an egress summary, the address of a selection, and what is new in Needs you. The
// components only draw these.

import { CANT_WAKE, formatWait, timelineRows, type Message, type TicketEvent } from "./model.ts";
import { Tally, sortRows, windowById } from "./endpoints.ts";
import { HUBS, type AgentNode, type Attention, type BarreLine, type Hub, type Selection } from "./graph.ts";

/** What an agent is doing now, in one line: its turn, the answer it waits for and since when, why it is parked, or its failing wake. */
export function doingNow(n: Pick<AgentNode, "state" | "reason" | "parked" | "wakeFailing" | "question" | "review">, now: number): string {
  const since = (at?: number) => (at === undefined ? "" : ` for ${formatWait(Math.max(0, now - at))}`);
  if (n.wakeFailing) return `${CANT_WAKE}${since(n.wakeFailing.since)}: ${n.wakeFailing.error}`;
  switch (n.state) {
    case "question":
      return `waiting for your answer${since(n.question?.at)}`;
    case "review":
      return `waiting for your review${since(n.review?.at)}`;
    case "blocked":
      return `blocked${n.reason ? `: ${n.reason}` : ""}`;
    case "turn":
      return "in a turn";
    case "gone":
      return "gone";
    default:
      return n.parked ? `parked${since(n.parked.since)}${n.parked.reason ? `: ${n.parked.reason}` : ""}` : "waiting for work";
  }
}

/** Whether `doingNow` only repeats the state chip beside it (in a turn, plain waiting): then the summary leaves the line out. */
export function plainState(n: Pick<AgentNode, "state" | "parked" | "wakeFailing">): boolean {
  return !n.wakeFailing && !n.parked && (n.state === "turn" || n.state === "waiting");
}

export interface EventLine {
  key: string;
  at?: string;
  title: string;
}

/** The last `n` rows of the ticket's Timeline (the same rows the ticket page draws), oldest first. */
export function lastEvents(events: TicketEvent[], n = 3): EventLine[] {
  return timelineRows(events)
    .slice(-n)
    .map((r) => ({ key: r.key, at: r.at, title: r.title }));
}

export interface EgressTop {
  name: string;
  count: number;
  refused: number;
}
export interface EgressSummary {
  top: EgressTop[];
  /** Refusals in the hour before `now`. */
  refusedLastHour: number;
}

/** The VM's busiest endpoints over the table's 24 hours (up to `max`), and its refusals in the last hour. */
export function egressSummary(lines: BarreLine[], now: number, max = 5): EgressSummary {
  const day = windowById("24h");
  const t = new Tally(now - day.ms, now + 1, day.bucket);
  t.addAll(lines);
  const top = sortRows(t.rows(), { key: "volume", desc: true })
    .slice(0, max)
    .map((r) => ({ name: r.key, count: r.connections, refused: r.refusals }));
  const hour = windowById("1h");
  const h = new Tally(now - hour.ms, now + 1, hour.bucket);
  h.addAll(lines);
  return { top, refusedLastHour: h.rows().reduce((s, r) => s + r.refusals, 0) };
}

/** The messages between an agent (by its VM) and a hub, and the last of them. */
export function between(messages: Message[], vm: string, hub: Hub): { count: number; last?: Message } {
  const who = (s?: string) => s === `worker:${vm}` || (s?.endsWith(`:${vm}`) ?? false);
  const list = messages.filter((m) => (who(m.from) && m.to === hub) || (who(m.to) && m.from === hub));
  return { count: list.length, last: list[list.length - 1] };
}

/** The `?sel=` value of a selection: `agent:<vm>`, `edge:<vm>:<hub>` or `hub:<name>`. */
export function selParam(s: Selection): string {
  if ("edge" in s) return `edge:${s.vm}:${s.hub}`;
  return s.node.startsWith("agent:") ? s.node : `hub:${s.node}`;
}

/** The selection a `?sel=` value names (without its ticket, which the graph knows), or nothing for a value that isn't one. */
export function parseSel(value: string | null | undefined): Selection | undefined {
  if (!value) return undefined;
  const hub = (h: string): h is Hub => (HUBS as string[]).includes(h);
  if (value.startsWith("agent:") && value.length > 6) return { node: value };
  if (value.startsWith("hub:") && hub(value.slice(4))) return { node: value.slice(4) };
  const m = /^edge:(.+):([a-z]+)$/.exec(value);
  if (m && hub(m[2])) return { edge: `${m[1]}|${m[2]}`, vm: m[1], hub: m[2] };
  return undefined;
}

/** The search string with `sel` set to the selection (or removed), keeping the other parameters. */
export function withSel(search: string, s: Selection | undefined): string {
  const p = new URLSearchParams(search);
  if (s) p.set("sel", selParam(s));
  else p.delete("sel");
  const q = p.toString().replace(/%3A/g, ":");
  return q ? `?${q}` : "";
}

/** What names an item of Needs you across renders (not how long it has waited). */
export const attentionKey = (a: Attention): string => `${a.kind}|${a.vm ?? ""}|${a.ticket ?? ""}|${a.at ?? ""}|${a.text}`;

/** How many of `items` were not there when the summary was opened (`opened` is their keys then). */
export function addedSince(opened: ReadonlySet<string>, items: Attention[]): number {
  return new Set(items.map(attentionKey).filter((k) => !opened.has(k))).size;
}
