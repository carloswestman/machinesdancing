import { useState } from "react";
import { Markdown } from "../markdown.tsx";
import { Badge, Moment } from "./ui.tsx";
import { GITHUB_CHOICE, REVIEW_LIMIT, VERDICT_WORDS, copyAndOpen, copyText, type Hands, type Posted, type Posting, type Review, type Verdict } from "../review.ts";
import { WriteError, toError } from "./Actions.tsx";
import type { ApiError } from "../model.ts";

const KIND = { approve: "allowed", changes: "refused", comment: "told" } as const;

/** `execCommand("copy")` on a selected, off-screen textarea, inside the click: it works over plain http, where `navigator.clipboard` doesn't exist. */
function execCopy(text: string): boolean {
  const area = document.createElement("textarea");
  area.value = text;
  area.setAttribute("readonly", "");
  area.style.cssText = "position:fixed;left:-9999px;top:0;opacity:0";
  document.body.appendChild(area);
  area.select();
  try {
    return document.execCommand("copy");
  } catch {
    return false;
  } finally {
    area.remove();
  }
}

/** The real clipboard and window. */
const browser: Hands = {
  writeText: (t) => copyText(t, { clipboard: navigator.clipboard, execCopy }),
  open: (url) => void window.open(url, "_blank", "noopener,noreferrer"),
};

/** The verdict as a chip: a glyph and a word. */
export function VerdictChip({ verdict }: { verdict: Review["verdict"] }) {
  return <Badge kind={KIND[verdict]}>{VERDICT_WORDS[verdict]}</Badge>;
}

const VERDICTS: Verdict[] = ["approve", "changes", "comment"];

/**
 * The lead's proposed review: verdict, text, when and for which commit. With `posting.can`, **Post** (and **Edit**, then Post)
 * posts it on GitHub through regisseur; without it, the button that copies it and opens the pull request. Once posted, it says so.
 */
export function ProposedReview({ review, hands = browser, id, from = "lead", posting, dismissed }: { review: Review; hands?: Hands; id?: string; from?: string; posting?: Posting; /** The human set it aside: it reads so in place of its buttons. */ dismissed?: boolean }) {
  const [said, setSaid] = useState<string>();
  const [editing, setEditing] = useState(false);
  const [verdict, setVerdict] = useState<Verdict>(review.verdict);
  const [text, setText] = useState(review.text);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<ApiError>();
  const [done, setDone] = useState<Posted>();
  const posted = posting?.posted ?? done;
  const edited = verdict !== review.verdict || text !== review.text;
  const tooLong = new TextEncoder().encode(text).length > REVIEW_LIMIT;
  const empty = text.trim() === "";
  const heading = `review-h-${id ?? ""}`;
  const post = async () => {
    if (!posting || busy || empty || tooLong) return;
    setBusy(true);
    setError(undefined);
    try {
      await posting.post(verdict, text);
      setDone({ verdict, edited });
      setEditing(false);
    } catch (e) {
      setError(toError(e));
    } finally {
      setBusy(false);
    }
  };
  const shown = posted ? posted.verdict : review.verdict;
  return (
    <section aria-labelledby={heading} className="panel min-w-0 space-y-2 p-4">
      <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1">
        <h3 id={heading} className="text-lg font-semibold">
          {from === "lead" ? "The lead's review" : "Proposed review"}
        </h3>
        <VerdictChip verdict={shown} />
        {posted && <Badge kind="told">posted</Badge>}
        <span className="text-xs text-muted">
          sent <Moment at={review.at} utc />
          {review.commit && (
            <>
              {" "}
              for commit <span className="font-mono">{review.commit}</span>
            </>
          )}
        </span>
      </div>
      {editing ? (
        <div className="space-y-2">
          <fieldset className="flex flex-wrap items-center gap-x-4 gap-y-1">
            <legend className="sr-only">Verdict</legend>
            {VERDICTS.map((v) => (
              <label key={v} className="flex items-center gap-1.5 text-sm">
                <input type="radio" name={`verdict-${id ?? ""}`} value={v} checked={verdict === v} disabled={busy} onChange={() => setVerdict(v)} />
                {VERDICT_WORDS[v]}
              </label>
            ))}
          </fieldset>
          <label className="block text-xs text-muted" htmlFor={`review-text-${id ?? ""}`}>
            The review, as it will be posted
          </label>
          <textarea
            id={`review-text-${id ?? ""}`}
            className="w-full rounded-md border border-line bg-raised p-2 font-mono text-sm text-fg"
            rows={12}
            value={text}
            disabled={busy}
            onChange={(e) => setText(e.target.value)}
          />
          {tooLong && <p className="text-xs text-red-600">Too long: GitHub's limit here is 64 KiB.</p>}
        </div>
      ) : (
        <div className="max-w-prose" aria-label="The review's text">
          <Markdown text={review.text} />
        </div>
      )}
      {posted ? (
        <p role="status" className="text-sm text-muted">
          Posted on GitHub as regisseur's App{posted.edited ? ", as you edited it" : ""}: {VERDICT_WORDS[posted.verdict]}.
          {posted.url && (
            <>
              {" "}
              <a href={posted.url} target="_blank" rel="noopener noreferrer">
                Open the review
              </a>
            </>
          )}
        </p>
      ) : dismissed ? (
        <p role="status" className="text-sm text-muted">
          dismissed
        </p>
      ) : (
        <div className="flex flex-wrap items-center gap-3">
          {posting?.can ? (
            <>
              <button type="button" className="btn" disabled={busy || empty || tooLong} onClick={() => void post()}>
                {busy ? "Posting…" : "Post"}
              </button>
              {editing ? (
                <button
                  type="button"
                  className="btn"
                  disabled={busy}
                  onClick={() => {
                    setEditing(false);
                    setVerdict(review.verdict);
                    setText(review.text);
                    setError(undefined);
                  }}
                >
                  Cancel
                </button>
              ) : (
                <button type="button" className="btn" disabled={busy} onClick={() => setEditing(true)}>
                  Edit
                </button>
              )}
              {error && (
                <button
                  type="button"
                  className="btn"
                  onClick={async () => setSaid((await copyAndOpen({ ...review, text, verdict }, hands)) === "copied" ? `Copied. On GitHub, choose ${GITHUB_CHOICE[verdict]}.` : "Couldn't copy: select the text above.")}
                >
                  Copy and open the pull request
                </button>
              )}
            </>
          ) : (
            <button
              type="button"
              className="btn"
              onClick={async () => setSaid((await copyAndOpen(review, hands)) === "copied" ? `Copied. On GitHub, choose ${GITHUB_CHOICE[review.verdict]}.` : "Couldn't copy: select the text above.")}
            >
              Copy and open the pull request
            </button>
          )}
          {said && (
            <span role="status" className="text-sm text-muted">
              {said}
            </span>
          )}
        </div>
      )}
      {error && <WriteError error={error} />}
      {!posted && !dismissed && !posting?.can && <p className="text-xs text-muted">A proposal: nothing was posted on GitHub.</p>}
    </section>
  );
}
