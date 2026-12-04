import { useState } from "react";
import { Markdown } from "../markdown.tsx";
import { Badge, time } from "./ui.tsx";
import { VERDICT_WORDS, copyAndOpen, type Hands, type Review } from "../review.ts";

const KIND = { approve: "allowed", changes: "refused", comment: "told" } as const;

/** The real clipboard and window. */
const browser: Hands = {
  writeText: (t) => navigator.clipboard.writeText(t),
  open: (url) => void window.open(url, "_blank", "noopener,noreferrer"),
};

/** The verdict as a chip: a glyph and a word. */
export function VerdictChip({ verdict }: { verdict: Review["verdict"] }) {
  return <Badge kind={KIND[verdict]}>{VERDICT_WORDS[verdict]}</Badge>;
}

/** The lead's proposed review: verdict, text, when and for which commit, and the button that copies it and opens the pull request. */
export function ProposedReview({ review, hands = browser }: { review: Review; hands?: Hands }) {
  const [said, setSaid] = useState<string>();
  return (
    <section aria-labelledby="review-h" className="panel min-w-0 space-y-2 p-4">
      <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1">
        <h3 id="review-h" className="text-lg font-semibold">
          The lead's review
        </h3>
        <VerdictChip verdict={review.verdict} />
        <span className="text-xs text-muted">
          sent {time(review.at) ? `at ${time(review.at)} UTC` : ""}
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
          onClick={async () => setSaid((await copyAndOpen(review, hands)) === "copied" ? "Copied; paste it into the review." : "Couldn't copy: select the text above.")}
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
