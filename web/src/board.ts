// The planning board (docs/design/conversations.md, "The board"): the instance's tickets in groups. Pure.

import { isDraft, isFinished, sortTickets, type Ticket, type TicketList } from "./model.ts";
import { isLeadTicket } from "./lead.ts";
import { roomOfTicket, type Room } from "./rooms.ts";

export interface Board {
  /** Proposed or written, not yet queued. */
  drafts: Ticket[];
  /** Waiting to start, in the order they will. */
  queued: Ticket[];
  /** Started and not finished: running, in review, blocked. */
  running: Ticket[];
  /** Done or cancelled, newest first. */
  finished: Ticket[];
  /** Leads that aren't finished: they are conversations, so only counted. */
  leads: number;
}

/** Groups the tickets for the board. `queue` is the order regisseur will start them in; a queued ticket it doesn't list goes last. */
export function board(tickets: Ticket[], queue: TicketList["queue"], choices?: TicketList["choices"]): Board {
  const lead = (t: Ticket) => isLeadTicket(t, choices);
  const rank = (t: Ticket) => {
    const i = (queue ?? []).indexOf(t.ticket);
    return i < 0 ? Infinity : i;
  };
  const live = tickets.filter((t) => !isFinished(t));
  const others = live.filter((t) => !lead(t));
  return {
    drafts: others.filter(isDraft).sort((a, b) => a.ticket.localeCompare(b.ticket)),
    queued: others.filter((t) => t.state === "queued" && !t.error).sort((a, b) => (rank(a) === rank(b) ? a.ticket.localeCompare(b.ticket) : rank(a) < rank(b) ? -1 : 1)),
    running: sortTickets(others.filter((t) => !isDraft(t) && (t.state !== "queued" || !!t.error))),
    finished: tickets.filter(isFinished).sort((a, b) => (b.finished ?? "").localeCompare(a.finished ?? "") || a.ticket.localeCompare(b.ticket)),
    leads: live.filter((t) => lead(t) && !isDraft(t)).length,
  };
}

/** "1 lead running", "3 leads running". */
export const leadsWord = (n: number): string => `${n} lead${n === 1 ? "" : "s"} running`;

/** Whether a ticket ever started: it has an agent, a room, or a record of turns or tokens (an agent worked on it). */
export function started(t: Ticket, rooms?: Room[]): boolean {
  return (t.agents?.length ?? 0) > 0 || !!t.turns || !!t.tokens || !!roomOfTicket(rooms, t.ticket);
}

/**
 * Which page a ticket has (docs/design/conversations.md): a document in Tickets before it starts (a draft,
 * a queued ticket, one finished without ever starting), a conversation in Messages from then on.
 */
export function pageFor(t: Ticket, rooms?: Room[]): "document" | "conversation" {
  if (t.error) return "conversation";
  if (t.state === "draft" || t.state === "queued") return "document";
  if (isFinished(t)) return started(t, rooms) ? "conversation" : "document";
  return "conversation";
}

/** The address of a ticket's page; every link to a ticket goes through it. `edit` opens a document editing. */
export function ticketPath(t: Ticket | string, rooms?: Room[], opts?: { edit?: boolean }): string {
  const id = typeof t === "string" ? t : t.ticket;
  const doc = typeof t === "string" ? false : pageFor(t, rooms) === "document";
  return `/${doc ? "tickets" : "messages"}/${encodeURIComponent(id)}${doc && opts?.edit ? "?edit" : ""}`;
}

/** "1st", "2nd", "3rd", "4th", "11th", "22nd". */
export function ordinal(n: number): string {
  const r = n % 100;
  const suffix = r >= 11 && r <= 13 ? "th" : ({ 1: "st", 2: "nd", 3: "rd" } as Record<number, string>)[n % 10] ?? "th";
  return `${n}${suffix}`;
}

/** A queued ticket's place in words ("2nd in the queue"), or undefined when `queue` doesn't list it. */
export function queuePlace(ticket: string, queue?: string[]): string | undefined {
  const i = (queue ?? []).indexOf(ticket);
  return i < 0 ? undefined : `${ordinal(i + 1)} in the queue`;
}
