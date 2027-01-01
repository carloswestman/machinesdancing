// Followers in the web app (docs/design/rooms.md#followers): which running leads the human may attach
// to a ticket, and who follows it now. Pure: no DOM.

import { isDraft, isFinished, type Ticket, type TicketList } from "./model.ts";
import { runningLeads } from "./lead.ts";

/** The most followers a ticket may have (regisseur's limit). */
export const MAX_FOLLOWERS = 3;

/** One lead that follows a ticket. */
export interface Following {
  lead: string;
  title: string;
  /** Its lead ticket has ended: it follows nothing now, and the entry is a record. */
  ended: boolean;
}

/** Whether a ticket can be followed at all: it exists, and is neither a draft (no room yet) nor finished. */
export const followable = (t: Ticket | undefined): t is Ticket => !!t && !t.error && !isDraft(t) && !isFinished(t);

/** The running leads to choose from under "Follow with": not the ticket itself, not one already following. None once it has the most. */
export function followChoices(list: Ticket[], ticket: Ticket, choices?: TicketList["choices"]): Ticket[] {
  const have = ticket.followers ?? [];
  if (!followable(ticket) || have.length >= MAX_FOLLOWERS) return [];
  return runningLeads(list, choices).filter((l) => l.ticket !== ticket.ticket && !have.includes(l.ticket) && (l.agents?.length ?? 0) > 0);
}

/** The leads following a ticket, in the order they were attached, each by its title and whether it's still running. */
export function followingNow(list: Ticket[], ticket: Ticket, choices?: TicketList["choices"]): Following[] {
  const running = new Set(runningLeads(list, choices).map((t) => t.ticket));
  return (ticket.followers ?? []).map((lead) => ({ lead, title: list.find((t) => t.ticket === lead)?.title || lead, ended: !running.has(lead) }));
}

/** The tickets a lead follows, as the list knows them: by title, in the order regisseur gave. */
export function followedBy(list: Ticket[], lead: Ticket): { ticket: string; title: string; state?: string }[] {
  return (lead.follows ?? []).map((id) => {
    const t = list.find((x) => x.ticket === id);
    return { ticket: id, title: t?.title || id, state: t?.state };
  });
}

/** A lead by a short name for the members line: its title cut to 14 characters, or its ticket id with no title. */
export const shortName = (title: string | undefined, id: string): string => {
  const t = (title ?? "").trim();
  return !t ? id : t.length > 14 ? `${t.slice(0, 13)}…` : t;
};

/** Whether the members line has a follow control or a follower to show. */
export const followShown = (ticket: Ticket, list: Ticket[], choices?: TicketList["choices"]): boolean =>
  followChoices(list, ticket, choices).length > 0 || (ticket.followers ?? []).length > 0;

/** Whether "+ lead" is offered on a pull request ready for review: no lead follows the ticket and one is running. */
export const followOffered = (ticket: Ticket, list: Ticket[], choices?: TicketList["choices"]): boolean =>
  (ticket.followers ?? []).length === 0 && followChoices(list, ticket, choices).length > 0;
