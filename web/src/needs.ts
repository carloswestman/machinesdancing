// What a conversation waits on the human for (docs/design/conversations.md, "Needs you"): its open
// questions, proposed reviews and proposed tickets, one short line each, in time order. Pure: no DOM.

import { bodyText, isRefused, openQuestions, type Message, type Ticket, type TicketEvent } from "./model.ts";
import { asReview, type ReviewPosting } from "./review.ts";
import { typeWord } from "./thread.ts";

export interface Need {
  /** The message to go to. */
  id: string;
  kind: "question" | "review" | "ticket";
  /** What kind, in words: "question", "proposed review", "proposed ticket". */
  word: string;
  /** Its first words. */
  text: string;
  at?: string;
  /** A proposal can be set aside; a question only answered. */
  dismissable: boolean;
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
export function needsYou(messages: Message[], o: { ticket?: Ticket; dismissed: ReadonlySet<string>; reviews?: ReviewPosting; tickets?: Ticket[] }): Need[] {
  if (o.ticket?.error || (o.ticket && (o.ticket.state === "done" || o.ticket.state === "cancelled"))) return [];
  const open = openQuestions(messages);
  const out: Need[] = [];
  for (const m of messages) {
    const base = { id: m.id, at: m.at };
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
      if (!later && !posted && stands) out.push({ ...base, kind: "review", word: typeWord(m), text: firstWords(review.text), dismissable: true });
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
