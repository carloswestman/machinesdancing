import { useState } from "react";
import { MEANING, Moment, cn } from "./ui.tsx";
import type { ApiError } from "../model.ts";
import type { Need } from "../needs.ts";
import { WriteError, toError } from "./Actions.tsx";

/** Scrolls the thread to a message; a question gets its answer box focused, a proposal is lit briefly. */
export function jumpTo(need: Pick<Need, "id" | "kind">, root: ParentNode = document): void {
  const el = Array.from(root.querySelectorAll<HTMLElement>("[data-msg]")).find((x) => x.dataset.msg === need.id);
  if (!el) return;
  el.scrollIntoView?.({ block: "center", behavior: "smooth" });
  if (need.kind === "question") {
    el.querySelector<HTMLElement>("textarea")?.focus({ preventScroll: true });
    return;
  }
  const meaning = need.kind === "review" ? MEANING.review : MEANING.question;
  el.classList.add("glow");
  el.style.setProperty("--glow", meaning.glow);
  setTimeout(() => {
    el.classList.remove("glow");
    el.style.removeProperty("--glow");
  }, 1500);
}

/**
 * The conversation's Needs you: one line for each open request (what kind, its first words, when), which
 * takes the reader to it in the thread. A proposal has Dismiss; a question clears only when answered.
 */
export function NeedsYou({ needs, jump = jumpTo, dismiss }: { needs: Need[]; jump?: (n: Need) => void; dismiss: (id: string) => Promise<void> }) {
  const [error, setError] = useState<ApiError>();
  if (needs.length === 0) return null;
  return (
    <section aria-labelledby="conv-needs-h" className="panel glow space-y-2 p-3" style={{ ["--glow" as string]: MEANING.question.glow }}>
      <h3 id="conv-needs-h" className="text-lg font-semibold">
        Needs you
      </h3>
      <ul className="divide-y divide-line">
        {needs.map((n) => {
          const m = n.kind === "review" ? MEANING.review : MEANING.question;
          return (
            <li key={n.id} data-kind={n.kind} className="flex w-full min-w-0 items-baseline gap-2 py-2 text-sm first:pt-0 last:pb-0">
              <button type="button" onClick={() => jump(n)} className="flex min-w-0 flex-1 flex-wrap items-baseline gap-x-2 text-left">
                <span className={cn("shrink-0 font-semibold", m.text)}>
                  <span aria-hidden>{m.glyph} </span>
                  {n.word}
                </span>
                <span className="min-w-0 truncate text-muted">{n.text}</span>
                {n.at && <Moment at={n.at} className="shrink-0 text-xs text-muted" />}
              </button>
              {n.dismissable && (
                <button
                  type="button"
                  className="btn shrink-0 !py-1 text-xs"
                  onClick={async () => {
                    setError(undefined);
                    try {
                      await dismiss(n.id);
                    } catch (e) {
                      setError(toError(e));
                    }
                  }}
                >
                  Dismiss
                </button>
              )}
            </li>
          );
        })}
      </ul>
      {error && <WriteError error={error} />}
    </section>
  );
}
