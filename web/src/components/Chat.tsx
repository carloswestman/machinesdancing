import { Fragment, useEffect, useRef } from "react";
import { bodyText, endpointTitle, isRefused, openQuestions, visibleRefs, type Message } from "../model.ts";
import { Link, Scroll, MEANING, cn, time } from "./ui.tsx";
import { answerKey } from "../drafts.ts";
import { AnswerBox } from "./Actions.tsx";
import { prLabel } from "../metrics.ts";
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

type Fields = { label: string; value?: string; link?: { href: string; text: string }; mono?: boolean }[];

/** The fields of a structured body (ready-for-review, review, conflict) as label and value; undefined for any other body. */
function bodyFields(m: Message): Fields | undefined {
  const b = m.body;
  if (!b || typeof b !== "object" || Array.isArray(b)) return undefined;
  const o = b as Record<string, unknown>;
  const s = (v: unknown) => (typeof v === "string" ? v : undefined);
  const pr = s(o.pull_request);
  const prField = { label: "Pull request", link: pr ? { href: pr, text: prLabel(pr) } : undefined };
  if (m.type === "ready-for-review") return [prField, { label: "Commit", value: s(o.head)?.slice(0, 7), mono: true }, { label: "Summary", value: s(o.summary) }];
  if (m.type === "review") {
    const r = s(o.review);
    return [{ label: "Review", link: r ? { href: r, text: `on ${prLabel(pr ?? r)}` } : undefined }, { label: "By", value: s(o.by) }, { label: "State", value: s(o.state)?.replace(/_/g, " ") }];
  }
  if (m.type === "conflict") return [prField, { label: "Files", value: Array.isArray(o.files) ? o.files.filter((f): f is string => typeof f === "string").join(", ") : undefined }];
  return undefined;
}

function ReadyFields({ f }: { f: Fields }) {
  return (
    <dl className="mt-1 grid grid-cols-[auto_minmax(0,1fr)] gap-x-3 gap-y-0.5 text-sm">
      {f.map((x) => (
        <Fragment key={x.label}>
          <dt className="text-muted">{x.label}</dt>
          <dd className={cn("min-w-0 whitespace-pre-wrap [overflow-wrap:anywhere]", x.mono && "font-mono")}>{x.link ? <Link href={x.link.href}>{x.link.text}</Link> : (x.value ?? "—")}</dd>
        </Fragment>
      ))}
    </dl>
  );
}

export function Bubble({ m, open, answer, note, ticket }: { m: Message; open: boolean; answer?: Answer; note?: string; ticket?: string }) {
  const fields = bodyFields(m);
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
              <span aria-hidden>✕ </span>{`refused${m.reason ? `: ${m.reason}` : ""}`}
            </span>
          )}
          <span className="ml-auto font-mono">{time(m.at)}</span>
        </header>
        {/* Agent text, as text: no markup, no style. */}
        {fields ? <ReadyFields f={fields} /> : <p className="mt-1 whitespace-pre-wrap text-sm [overflow-wrap:anywhere]">{bodyText(m)}</p>}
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
export function Chat({ messages, answer, className, ticket }: { messages: Message[]; answer?: Answer; className?: string; ticket?: string }) {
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
          <Bubble key={m.id} m={m} open={open.has(m.id)} answer={answer} note={noteOf(m, ids)} ticket={ticket} />
        ))}
        <li ref={end} aria-hidden />
      </ol>
    </Scroll>
  );
}
