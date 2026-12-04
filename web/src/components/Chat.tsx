import { useEffect, useRef } from "react";
import { bodyText, endpointTitle, isRefused, openQuestions, type Message } from "../model.ts";
import { Link, Scroll, MEANING, cn, time } from "./ui.tsx";
import { answerKey } from "../drafts.ts";
import { AnswerBox } from "./Actions.tsx";
import { asReview } from "../review.ts";
import { VerdictChip } from "./Review.tsx";

function who(from: string): { name: string; side: "left" | "right" } {
  return { name: from, side: from === "human" ? "right" : "left" };
}

/** `answer`, when given, puts a box under each open question; it resolves when the answer is sent. */
export type Answer = (question: Message, text: string) => Promise<void>;

/** What a `reply` says it answers: the id of a note, when that note is in the list. */
function noteOf(m: Message, ids: ReadonlySet<string>): string | undefined {
  const b = m.body;
  const n = m.type === "reply" && b && typeof b === "object" ? (b as { note?: unknown }).note : undefined;
  return typeof n === "string" && ids.has(n) ? n : undefined;
}

export function Bubble({ m, open, answer, note }: { m: Message; open: boolean; answer?: Answer; note?: string }) {
  const { name, side } = who(m.from);
  const refused = isRefused(m);
  const glow = refused ? MEANING.refused.glow : open ? MEANING.question.glow : "transparent";
  return (
    <li data-msg={m.id} className={cn("arrive flex", side === "right" ? "justify-end" : "justify-start")}>
      <article
        className={cn("glow min-w-0 max-w-[min(42rem,92%)] rounded-lg border border-line px-3 py-2", side === "right" ? "bg-raised" : "bg-panel")}
        style={{ ["--glow" as string]: glow }}
      >
        <header className="flex flex-wrap items-baseline gap-x-2 text-xs text-muted">
          <span className="font-mono font-semibold text-fg" title={endpointTitle(name)}>
            {name}
            {name === "system" && <span className="sr-only"> (regisseur, the control plane)</span>}
          </span>
          <span aria-hidden>→</span>
          <span className="sr-only">to</span>
          <span className="font-mono" title={endpointTitle(m.to)}>
            {m.to ?? "?"}
            {m.to === "system" && <span className="sr-only"> (regisseur, the control plane)</span>}
          </span>
          <span className="chip !py-0">{m.type}</span>
          {asReview(m) && <VerdictChip verdict={asReview(m)!.verdict} />}
          {open && (
            <span className={cn("font-semibold", MEANING.question.text)}>
              <span aria-hidden>? </span>waiting for an answer
            </span>
          )}
          {refused && (
            <span className={cn("font-semibold", MEANING.refused.text)}>
              <span aria-hidden>✕ </span>{`refused${m.reason ? `: ${m.reason}` : ""}`}
            </span>
          )}
          <span className="ml-auto font-mono">{time(m.at)}</span>
        </header>
        {/* Agent text, as text: no markup, no style. */}
        <p className="mt-1 whitespace-pre-wrap text-sm [overflow-wrap:anywhere]">{bodyText(m)}</p>
        {note && (
          <p className="mt-1 text-xs">
            <a
              href={`#${note}`}
              className="text-muted"
              onClick={(e) => {
                e.preventDefault();
                const el = Array.from(e.currentTarget.closest("ol")?.children ?? []).find((c) => (c as HTMLElement).dataset.msg === note);
                el?.scrollIntoView({ block: "center", behavior: "smooth" });
              }}
            >
              ↩ to your note
            </a>
          </p>
        )}
        {m.refs && m.refs.length > 0 && (
          <ul className="mt-2 flex flex-wrap gap-x-3 gap-y-1 text-xs">
            {m.refs.map((r) => (
              <li key={r} className="min-w-0 [overflow-wrap:anywhere]">
                <span className="text-muted">ref </span>
                <Link href={r}>{r}</Link>
              </li>
            ))}
          </ul>
        )}
        {open && answer && <AnswerBox send={(text) => answer(m, text)} draftKey={answerKey(m.id)} />}
      </article>
    </li>
  );
}

export function Chat({ messages, answer, className }: { messages: Message[]; answer?: Answer; className?: string }) {
  const open = openQuestions(messages);
  const ids = new Set(messages.map((m) => m.id));
  const end = useRef<HTMLLIElement>(null);
  const n = messages.length;
  useEffect(() => {
    end.current?.scrollIntoView({ block: "end" });
  }, [n]);
  if (n === 0) return <p className="p-4 text-sm text-muted">No messages for this ticket yet.</p>;
  return (
    <Scroll className={className ?? "h-[60vh] min-h-72"}>
      <ol className="space-y-3 p-3" aria-label="Conversation">
        {messages.map((m) => (
          <Bubble key={m.id} m={m} open={open.has(m.id)} answer={answer} note={noteOf(m, ids)} />
        ))}
        <li ref={end} aria-hidden />
      </ol>
    </Scroll>
  );
}
