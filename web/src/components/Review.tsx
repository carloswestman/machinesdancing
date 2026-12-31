import { useState } from "react";
import { Markdown } from "../markdown.tsx";
import { Badge, Moment } from "./ui.tsx";
import { GITHUB_CHOICE, VERDICT_WORDS, copyAndOpen, copyText, type Hands, type Review } from "../review.ts";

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

/** The lead's proposed review: verdict, text, when and for which commit, and the button that copies it and opens the pull request. */
export function ProposedReview({ review, hands = browser, id, from = "lead" }: { review: Review; hands?: Hands; id?: string; from?: string }) {
  const [said, setSaid] = useState<string>();
  return (
    <section aria-labelledby={`review-h-${id ?? ""}`} className="panel min-w-0 space-y-2 p-4">
      <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1">
        <h3 id={`review-h-${id ?? ""}`} className="text-lg font-semibold">
          {from === "lead" ? "The lead's review" : "Proposed review"}
        </h3>
        <VerdictChip verdict={review.verdict} />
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
      <div className="max-w-prose" aria-label="The review's text">
        <Markdown text={review.text} />
      </div>
      <div className="flex flex-wrap items-center gap-3">
        <button
          type="button"
          className="btn"
          onClick={async () => setSaid((await copyAndOpen(review, hands)) === "copied" ? `Copied. On GitHub, choose ${GITHUB_CHOICE[review.verdict]}.` : "Couldn't copy: select the text above.")}
        >
          Copy and open the pull request
        </button>
        {said && (
          <span role="status" className="text-sm text-muted">
            {said}
          </span>
        )}
      </div>
      <p className="text-xs text-muted">A proposal: nothing was posted on GitHub.</p>
    </section>
  );
}
