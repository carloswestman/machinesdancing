// The lead in the web app: which ticket is the lead, what it says about itself, the ticket that
// starts one. Pure: no DOM. A lead is a ticket underneath (a role that delivers `messages`), and a
// conversation in the app.

import { agentStatus, parkedWord, isDraft, isFinished, waitOf, type Agent, type Ticket, type TicketList } from "./model.ts";
import { LEAD_ROLE, isLeadRole } from "./graph.ts";
import { firstLines } from "./text.ts";

type Choices = TicketList["choices"];

/** Every role that delivers messages in this instance (a lead's role), in the instance's order. */
export function leadRoles(c: Choices): string[] {
  return c?.roles.filter((r) => r.delivers === "messages").map((r) => r.role) ?? [];
}

/** The first role that delivers messages, or none. */
export function leadRole(c: Choices): string | undefined {
  return leadRoles(c)[0];
}

/** Whether the Messages tab is shown for want of rooms: not once the instance's roles are known and none delivers messages. */
export function hasLeadTab(c: Choices): boolean {
  return c === undefined || leadRoles(c).length > 0;
}

/** Whether a ticket is a lead's: its role delivers messages (or is `lead`, when the instance's roles aren't known). The graph's rule too. */
export function isLeadTicket(t: Ticket, c?: Choices): boolean {
  return !!t.role && !t.error && isLeadRole(t.role, c);
}

/** The leads that are running: queued or starting, or in flight (not finished, not a draft). regisseur allows one running agent per messages role. */
export function runningLeads(list: Ticket[], c?: Choices): Ticket[] {
  return list.filter((t) => isLeadTicket(t, c) && !isFinished(t) && !isDraft(t));
}

/** The running lead of one role, if it has one. */
export function runningLead(list: Ticket[], c?: Choices, role?: string): Ticket | undefined {
  return runningLeads(list, c).find((t) => role === undefined || t.role === role);
}

const two = (n: number) => String(n).padStart(2, "0");

/** `lead-1203-2031`: the role's name, then UTC month, day, hour, minute. */
export function leadId(at: Date, role = LEAD_ROLE): string {
  return `${role}-${two(at.getUTCMonth() + 1)}${two(at.getUTCDate())}-${two(at.getUTCHours())}${two(at.getUTCMinutes())}`;
}

/** The title of a lead's ticket: the first line of what the human wrote, kept short. */
export function leadTitle(text: string): string {
  const line = firstLines(text, 1).trim();
  return line.length > 80 ? `${line.slice(0, 79).trimEnd()}…` : line;
}

/** The request body that starts a lead: a queued ticket for the role (`which`, or the first that delivers messages), with the text as its task. Undefined if there's no text or no role to start. */
export function startBody(text: string, c: Choices, at: Date = new Date(), which?: string) {
  const role = which ?? leadRole(c);
  const t = text.trim();
  if (!role || !t) return undefined;
  return { id: leadId(at, role), title: leadTitle(t), text: t, role, state: "queued" as const };
}

/** The VM of the lead, once it has one. */
export function leadAgent(t: Ticket): Agent | undefined {
  return t.agents?.[0];
}

export type LeadStatus = "starting" | "thinking" | "asking" | "idle" | "blocked" | "parked";

export function leadStatus(t: Ticket): LeadStatus {
  const a = leadAgent(t);
  if (!a) return t.state === "blocked" ? "blocked" : "starting";
  if (agentStatus(a).blocked || t.state === "blocked") return "blocked";
  if (a.status === "parked") return "parked";
  if (a.in_turn) return "thinking";
  if (waitOf(a)?.kind === "question") return "asking";
  return "idle";
}

const WORDS: Record<LeadStatus, string> = {
  starting: "Starting the lead…",
  thinking: "thinking",
  asking: "waiting for you: a question is open",
  idle: "idle: waiting for a note",
  blocked: "blocked",
  parked: "parked",
};

/** The quiet line under the title: its state, and its turns and tokens against its budget. */
export function leadLine(t: Ticket): string {
  const s = leadStatus(t);
  const a = leadAgent(t);
  const bits = [WORDS[s]];
  if (s === "blocked" && (t.reason || (a && agentStatus(a).reason))) bits.push(t.reason || agentStatus(a!).reason!);
  if (s === "parked" && a?.parked_reason) bits[0] = parkedWord(a.parked_reason);
  if (a) {
    const of = (n: number, max?: number | null) => (max ? `${n.toLocaleString()} of ${max.toLocaleString()}` : n.toLocaleString());
    bits.push(`turns ${of(a.turns, a.budget?.turns)}`, `tokens ${of(a.tokens, a.budget?.tokens)}`);
  }
  return bits.join(" · ");
}

/** What the running lead costs the others: the slot it holds, the tickets waiting, and, when some wait, how to free it. Undefined until the list says. */
export function slotLine(slots: TicketList["slots"], queue: TicketList["queue"]): string | undefined {
  if (!slots) return undefined;
  const bits = [slots.max ? `holds 1 of ${slots.max} slots` : "holds 1 slot"];
  const n = queue?.length ?? 0;
  if (n > 0) bits.push(`${n} ticket${n === 1 ? "" : "s"} queued`, "Close the lead to free its slot");
  return bits.join(" · ");
}

const WEIGHT = (t: Ticket) => (isDraft(t) ? 0 : isFinished(t) ? 2 : 1);

/** Every ticket this lead proposed (their `origin` is its `ROLE:VM`), in any state: the drafts first (they need the human), then the open ones, then the finished, newest first. */
export function leadProposed(list: Ticket[], t: Ticket): Ticket[] {
  const vm = leadAgent(t)?.vm;
  if (!vm) return [];
  const origin = `${t.role ?? LEAD_ROLE}:${vm}`;
  return list
    .filter((d) => d.origin === origin)
    .sort((a, b) => WEIGHT(a) - WEIGHT(b) || (WEIGHT(a) === 2 ? (b.finished ?? "").localeCompare(a.finished ?? "") : 0) || a.ticket.localeCompare(b.ticket));
}

/** More tickets than this get a count in the heading. */
export const FEW_DRAFTS = 3;

/** Whether a ticket's role delivers pull requests, by what its role delivers and never by its name: a role that isn't a lead's (when the roles aren't known, any but `lead`). */
export function deliversPullRequests(t: Ticket | undefined, c?: Choices): boolean {
  if (!t?.role || t.error) return false;
  const known = c?.roles.find((r) => r.role === t.role);
  return known ? known.delivers !== "messages" : !isLeadRole(t.role, c);
}
