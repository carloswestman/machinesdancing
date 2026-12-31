// The planning board (docs/design/conversations.md, "The board"): the instance's tickets in groups. Pure.

import { isDraft, isFinished, sortTickets, type Ticket, type TicketList } from "./model.ts";
import { isLeadTicket } from "./lead.ts";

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
