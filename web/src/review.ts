// A review the lead proposed (`propose-review`): which one a ticket shows, and the button that
// copies it and opens the pull request. Pure: the clipboard and the window come in as arguments.

import { refsUrl, safeUrl, taskUrl, type Message, type Ticket, type TicketEvent } from "./model.ts";

export type Verdict = "approve" | "changes" | "comment";

export interface Review {
  id: string;
  at?: string;
  verdict: Verdict;
  text: string;
  pullRequest: string;
  /** The commit the lead says it reviewed: the proposal's `commit`, else the one the text names. */
  commit?: string;
  /** Whether the proposal itself carries the commit: Post needs it (regisseur refuses without). */
  commitInProposal: boolean;
}

const VERDICTS: Verdict[] = ["approve", "changes", "comment"];

/** The words of the verdict chip. */
export const VERDICT_WORDS: Record<Verdict, string> = { approve: "approve", changes: "changes requested", comment: "comment" };

/** The commit a review's text names: "commit abc1234" or "reviewed `abc1234…`". */
export function reviewedCommit(text: string): string | undefined {
  return /\b(?:commit|reviewed)\s+`?([0-9a-f]{7,40})\b/i.exec(text)?.[1];
}

/** A message as a review, if it is a well-formed `propose-review` that wasn't refused. */
export function asReview(m: Message): Review | undefined {
  if (m.type !== "propose-review" || (m.outcome && m.outcome !== "accepted")) return undefined;
  const b = m.body as { verdict?: unknown; text?: unknown; pull_request?: unknown; commit?: unknown } | null | undefined;
  if (!b || typeof b.text !== "string" || !VERDICTS.includes(b.verdict as Verdict) || typeof b.pull_request !== "string") return undefined;
  const named = typeof b.commit === "string" && /^[0-9a-f]{7,40}$/i.test(b.commit) ? b.commit : undefined;
  return { id: m.id, at: m.at, verdict: b.verdict as Verdict, text: b.text, pullRequest: b.pull_request, commit: named ?? reviewedCommit(b.text), commitInProposal: !!named };
}

/** Whether a review concerns a ticket: it names the ticket's file in its instance's work repo (the whole URL) in its refs, or its pull request. */
export function concerns(m: Message, r: Review, t: Ticket): boolean {
  return !!m.refs?.some((x) => x === t.ticket) || refsUrl(m.refs, taskUrl(t.work, t.ticket)) || (!!t.pull_request && t.pull_request === r.pullRequest);
}

/** The lead's latest proposed review of a ticket, when the ticket is in review. */
export function latestReview(messages: Message[], t: Ticket): Review | undefined {
  if (t.state !== "review") return undefined;
  let found: Review | undefined;
  for (const m of messages) {
    const r = asReview(m);
    if (r && concerns(m, r, t) && (!found || r.id > found.id)) found = r;
  }
  return found;
}

/** The latest review proposed in a conversation, whatever ticket it concerns (the console shows it inline). */
export function latestProposedReview(messages: Message[]): Review | undefined {
  let found: Review | undefined;
  for (const m of messages) {
    const r = asReview(m);
    if (r && (!found || r.id > found.id)) found = r;
  }
  return found;
}

export interface Hands {
  writeText: (text: string) => Promise<void>;
  open: (url: string) => void;
}

/** Copies the review's text, then opens the pull request in a new tab. Resolves to what happened, for the button to say. */
export async function copyAndOpen(r: Review, hands: Hands): Promise<"copied" | "copy-failed"> {
  let result: "copied" | "copy-failed" = "copied";
  try {
    await hands.writeText(r.text);
  } catch {
    result = "copy-failed";
  }
  const url = safeUrl(r.pullRequest);
  if (url) hands.open(url);
  return result;
}

/** What a browser offers for copying: the clipboard (only on a secure origin, so not over plain http) and the old way, a selected textarea and `execCommand("copy")`. */
export interface Copier {
  clipboard?: { writeText: (text: string) => Promise<void> };
  /** Puts the text in an off-screen textarea, selects it, runs `execCommand("copy")` and removes it; says whether it worked. */
  execCopy: (text: string) => boolean;
}

/** Copies with the clipboard where there is one, and with `execCopy` when there isn't or it throws. */
export async function copyText(text: string, c: Copier): Promise<void> {
  if (c.clipboard?.writeText) {
    try {
      await c.clipboard.writeText(text);
      return;
    } catch {
      // fall through to the old way
    }
  }
  if (!c.execCopy(text)) throw new Error("copy is not available");
}

/** What to pick on GitHub: the verdict isn't in the text that's pasted. */
export const GITHUB_CHOICE: Record<Verdict, string> = { approve: "Approve", changes: "Request changes", comment: "Comment" };

/** The most regisseur takes of a review's text (64 KiB). */
export const REVIEW_LIMIT = 64 * 1024;

/** A review regisseur posted, as its `review.posted` event says it. */
export interface Posted {
  verdict: Verdict;
  /** Whether the human changed the lead's text or verdict before posting. */
  edited: boolean;
  at?: string;
  /** The review's page on GitHub. */
  url?: string;
}

/** The reviews posted through regisseur, by the id of the proposal, from a ticket's events. */
export function postedOf(events: readonly TicketEvent[] | undefined): Record<string, Posted> {
  const out: Record<string, Posted> = {};
  for (const e of events ?? []) {
    if (e.event !== "review.posted" || typeof e.proposal !== "string" || !VERDICTS.includes(e.verdict as Verdict)) continue;
    out[e.proposal] = { verdict: e.verdict as Verdict, edited: e.edited === true, at: e.at, url: safeUrl(e.review) };
  }
  return out;
}

/** What the page knows to offer Post on proposed reviews. */
export interface ReviewPosting {
  /** The instance turns it on (`post_reviews`). */
  enabled: boolean;
  tickets: Ticket[];
  posted: Record<string, Posted>;
  /** Posts the review of `ticket`'s pull request as the human has it now; rejects with regisseur's reason. */
  post: (ticket: string, proposal: string, verdict: Verdict, text: string) => Promise<void>;
}

/** What one proposed review gets: whether Post is offered, whether it was posted, and the call. */
export interface Posting {
  can: boolean;
  posted?: Posted;
  post: (verdict: Verdict, text: string) => Promise<void>;
}

/** Post is offered on the latest proposal of a pull request whose ticket is in review, when the instance turns it on and it isn't posted yet. */
export function postingFor(r: Review, messages: Message[], p: ReviewPosting): Posting {
  const ticket = p.tickets.find((t) => t.pull_request === r.pullRequest);
  const posted = p.posted[r.id];
  const later = messages.some((m) => {
    const x = asReview(m);
    return !!x && x.pullRequest === r.pullRequest && x.id > r.id;
  });
  return { can: p.enabled && !posted && !later && ticket?.state === "review", posted, post: (v, t) => (ticket ? p.post(ticket.ticket, r.id, v, t) : Promise.reject(new Error("no ticket in review has this pull request"))) };
}
