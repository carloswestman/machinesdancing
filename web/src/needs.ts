// What a conversation waits on the human for (docs/design/conversations.md, "Needs you"): its open
// questions, proposed reviews and proposed tickets, one short line each, in time order. Pure: no DOM.

import { bodyText, isRefused, openQuestions, safeUrl, type Message, type Ticket, type TicketEvent } from "./model.ts";
import { asReview, type ReviewPosting } from "./review.ts";
import { typeWord } from "./thread.ts";

export interface Need {
  /** The message to go to. */
  id: string;
  kind: "question" | "review" | "ticket" | "ready";
  /** What kind, in words: "question", "proposed review", "proposed ticket". */
  word: string;
  /** Its first words. */
  text: string;
  at?: string;
  /** A proposal can be set aside; a question only answered. */
  dismissable: boolean;
  /** A pull request ready for review: where to open it, and the number. */
  open?: { url: string; label: string };
  /** A proposal that isn't in this room's thread: its card is in the right pane. `lead` is the ticket of the room it was sent in. */
  pane?: { lead: string };
}

const SHORT = 80;

/** The first words of a text: its first line, cut to a short line. */
export function firstWords(text: string): string {
  const line = text.replace(/^[\s#>*`-]+/, "").split("\n")[0].trim();
  return line.length > SHORT ? `${line.slice(0, SHORT - 1).trimEnd()}…` : line;
}

/** The ids of the proposals the human dismissed, from the ticket's events. */
export function dismissedOf(events: readonly TicketEvent[] | undefined, more?: ReadonlySet<string>): Set<string> {
  const out = new Set(more);
  for (const e of events ?? []) if (e.event === "ask.dismissed" && typeof e.message === "string") out.add(e.message);
  return out;
}

/**
 * The open requests of a conversation, oldest first. A question is open until answered; a proposed review
 * until posted, dismissed, overtaken by a later proposal of its pull request, or its ticket leaves review; a
 * proposed ticket while its ticket is a draft, so Queue and Discard end it. A finished ticket asks nothing.
 */
export function needsYou(
  thread: Message[],
  o: {
    ticket?: Ticket;
    dismissed: ReadonlySet<string>;
    reviews?: ReviewPosting;
    tickets?: Ticket[];
    /** The ticket's role delivers pull requests: its ready-for-review is a request, and a lead's proposed review of its pull request is too. */
    delivers?: boolean;
    /** The ticket's own events, for the reviews posted through regisseur. */
    events?: readonly TicketEvent[];
    /** What the leads' rooms hold (`lead`: the ticket of the room), for a proposed review of this ticket's pull request. */
    leads?: { lead: string; messages: Message[] }[];
  },
): Need[] {
  if (o.ticket?.error || (o.ticket && (o.ticket.state === "done" || o.ticket.state === "cancelled"))) return [];
  const pr = o.ticket?.pull_request;
  const own = o.delivers && o.ticket?.state === "review" && pr ? o.ticket : undefined;
  const fromLead = new Map<string, string>();
  const leadMessages: Message[] = [];
  for (const l of own ? (o.leads ?? []) : [])
    for (const m of l.messages) {
      if (asReview(m)?.pullRequest !== pr || fromLead.has(m.id)) continue;
      fromLead.set(m.id, l.lead);
      leadMessages.push(m);
    }
  const messages = [...thread.filter((m) => !fromLead.has(m.id)), ...leadMessages].sort((a, b) => (a.id < b.id ? -1 : a.id > b.id ? 1 : 0));
  const open = openQuestions(thread);
  const out: Need[] = [];
  const ready = own ? readyNeed(thread, own, o.events) : undefined;
  for (const m of messages) {
    const base = { id: m.id, at: m.at };
    if (ready && ready.id === m.id) {
      out.push(ready);
      continue;
    }
    if (open.has(m.id)) {
      out.push({ ...base, kind: "question", word: "question", text: firstWords(bodyText(m)), dismissable: false });
      continue;
    }
    if (isRefused(m) || o.dismissed.has(m.id)) continue;
    const review = asReview(m);
    if (review) {
      const later = messages.some((x) => {
        const r = asReview(x);
        return !!r && r.pullRequest === review.pullRequest && r.id > review.id;
      });
      const posted = !!o.reviews?.posted[review.id];
      const stands = (o.reviews?.tickets ?? o.tickets ?? []).some((t) => t.pull_request === review.pullRequest && t.state === "review");
      const lead = fromLead.get(m.id);
      const replaced = !!lead && thread.some((x) => x.type === "ready-for-review" && !isRefused(x) && x.id > review.id);
      if (!later && !posted && stands && !replaced) out.push({ ...base, kind: "review", word: typeWord(m), text: firstWords(review.text), dismissable: true, ...(lead ? { pane: { lead } } : {}) });
      continue;
    }
    if (m.type === "propose-ticket") {
      const b = m.body as { id?: unknown; title?: unknown } | null;
      const t = typeof b?.id === "string" ? (o.tickets ?? []).find((x) => x.ticket === b.id) : undefined;
      if (t?.state === "draft") out.push({ ...base, kind: "ticket", word: typeWord(m), text: firstWords(typeof b?.title === "string" && b.title ? b.title : t.title || t.ticket), dismissable: true });
    }
  }
  return out;
}

/**
 * A pull request ready for review, of a ticket in `review`: the latest accepted `ready-for-review`, unless a newer
 * one replaced it (it is the latest) or a review was posted through regisseur after it. A review by someone else
 * on GitHub, a merge and the ticket leaving `review` end it as the ticket's state does. It has no Dismiss: the worker waits on it.
 */
export function readyNeed(messages: Message[], ticket: Ticket, events?: readonly TicketEvent[]): Need | undefined {
  if (ticket.state !== "review") return undefined;
  let m: Message | undefined;
  for (const x of messages) if (x.type === "ready-for-review" && !isRefused(x) && (!m || x.id > m.id)) m = x;
  if (!m) return undefined;
  if ((events ?? []).some((e) => e.event === "review.posted" && typeof e.proposal === "string" && e.proposal > m.id)) return undefined;
  const b = m.body as { pull_request?: unknown; summary?: unknown } | null;
  const url = safeUrl(b?.pull_request) ?? safeUrl(ticket.pull_request);
  const no = url ? /\/pull\/(\d+)/.exec(url)?.[1] : undefined;
  return {
    id: m.id,
    at: m.at,
    kind: "ready",
    word: no ? `Pull request #${no} ready for review` : "Pull request ready for review",
    text: typeof b?.summary === "string" ? firstWords(b.summary) : "",
    dismissable: false,
    ...(url ? { open: { url, label: "Open the pull request" } } : {}),
  };
}
