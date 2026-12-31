// A review the lead proposed (`propose-review`): which one a ticket shows, and the button that
// copies it and opens the pull request. Pure: the clipboard and the window come in as arguments.

import { refsUrl, safeUrl, taskUrl, type Message, type Ticket } from "./model.ts";

export type Verdict = "approve" | "changes" | "comment";

export interface Review {
  id: string;
  at?: string;
  verdict: Verdict;
  text: string;
  pullRequest: string;
  /** The commit the text says it reviewed, if it says. */
  commit?: string;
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
  const b = m.body as { verdict?: unknown; text?: unknown; pull_request?: unknown } | null | undefined;
  if (!b || typeof b.text !== "string" || !VERDICTS.includes(b.verdict as Verdict) || typeof b.pull_request !== "string") return undefined;
  return { id: m.id, at: m.at, verdict: b.verdict as Verdict, text: b.text, pullRequest: b.pull_request, commit: reviewedCommit(b.text) };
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
