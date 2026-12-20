import { Fragment, useEffect, useRef, useState } from "react";
import { bodyText, endpointTitle, isRefused, openQuestions, visibleRefs, type Message } from "../model.ts";
import { Link, Scroll, MEANING, cn, time } from "./ui.tsx";
import { answerKey } from "../drafts.ts";
import { AnswerBox } from "./Actions.tsx";
import { read, shortReason, type Read, type Schemas, type Value } from "../fields.ts";
import { useTypes } from "../hooks.ts";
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

/** Whether a ref is the page of the ticket this conversation is on: noise there. */
function isOwnTicket(ref: string, ticket?: string): boolean {
  if (!ticket) return false;
  try {
    return decodeURIComponent(new URL(ref).pathname).endsWith(`/tickets/${ticket}.md`);
  } catch {
    return false;
  }
}

function Val({ v }: { v: Value }) {
  if (v.kind === "link") return <Link href={v.href}>{v.text}</Link>;
  if (v.kind === "mono") return <span className="font-mono">{v.text}</span>;
  if (v.kind === "long") return <Folded text={v.text} />;
  if (v.kind === "list")
    return (
      <ul>
        {v.items.map((x, i) => (
          <li key={i}>{x}</li>
        ))}
      </ul>
    );
  return <>{v.text}</>;
}

/** A long text, folded to a few lines, with "show more" in place. */
function Folded({ text }: { text: string }) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <div className={cn(!open && "line-clamp-6")}>{text}</div>
      <button type="button" className="mt-0.5 block text-xs text-muted underline" aria-expanded={open} onClick={() => setOpen(!open)}>
        {open ? "show less" : "show more"}
      </button>
    </>
  );
}

/** A body read through its type's schema: the headline, then the other fields as label and value. */
function Fields({ r }: { r: Read }) {
  return (
    <>
      {r.headline && (
        <div className={cn("mt-1 whitespace-pre-wrap text-sm [overflow-wrap:anywhere]", r.bold && "font-semibold")}>
          <Val v={r.headline} />
        </div>
      )}
      {r.rows.length > 0 && (
        <dl className="mt-1 grid grid-cols-[auto_minmax(0,1fr)] gap-x-3 gap-y-0.5 text-sm">
          {r.rows.map((x) => (
            <Fragment key={x.label}>
              <dt className="text-muted">{x.label}</dt>
              <dd className="min-w-0 whitespace-pre-wrap [overflow-wrap:anywhere]">
                <Val v={x.value} />
              </dd>
            </Fragment>
          ))}
        </dl>
      )}
    </>
  );
}

export function Bubble({ m, open, answer, note, ticket, types }: { m: Message; open: boolean; answer?: Answer; note?: string; ticket?: string; types?: Schemas }) {
  const fields = read(m.body, types?.[m.type]);
  const refs = visibleRefs(m).filter((r) => !isOwnTicket(r, ticket));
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
              <span aria-hidden>✕ </span>{`refused${m.reason ? `: ${shortReason(m.reason)}` : ""}`}
            </span>
          )}
          <span className="ml-auto font-mono">{time(m.at)}</span>
        </header>
        {/* Agent text, as text: no markup, no style. */}
        {fields && (fields.headline || fields.rows.length > 0) ? <Fields r={fields} /> : <p className="mt-1 whitespace-pre-wrap text-sm [overflow-wrap:anywhere]">{bodyText(m)}</p>}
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
        {refs.length > 0 && (
          <ul className="mt-2 flex flex-wrap gap-x-3 gap-y-1 text-xs">
            {refs.map((r) => (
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

/** `ticket`: the ticket this is the conversation of; a ref to its own page isn't shown. */
export function Chat({ messages, answer, className, ticket, types }: { messages: Message[]; answer?: Answer; className?: string; ticket?: string; types?: Schemas }) {
  const fetched = useTypes().data?.types;
  const schemas = types ?? fetched;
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
          <Bubble key={m.id} m={m} open={open.has(m.id)} answer={answer} note={noteOf(m, ids)} ticket={ticket} types={schemas} />
        ))}
        <li ref={end} aria-hidden />
      </ol>
    </Scroll>
  );
}
