import { Fragment, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { bodyText, endpointTitle, isRefused, openQuestions, safeUrl, visibleRefs, type Message } from "../model.ts";
import { Link, Scroll, MEANING, Moment, cn } from "./ui.tsx";
import { answerKey } from "../drafts.ts";
import { AnswerBox } from "./Actions.tsx";
import { read, shortReason, type Read, type Schemas, type Value } from "../fields.ts";
import { useTypes } from "../hooks.ts";
import { asReview, postingFor, type Review, type ReviewPosting } from "../review.ts";
import { ProposedReview, VerdictChip } from "./Review.tsx";
import { jumpTo } from "./NeedsYou.tsx";
import { EventRow } from "./EventLine.tsx";
import { Rail } from "./Rail.tsx";
import { threadItems, type ThreadItem, toWord, typeWord, whoWord } from "../thread.ts";
import type { Ticket, TicketEvent } from "../model.ts";
import { DraftActions } from "./Tickets.tsx";
import { go, pageHref } from "../route.ts";
import { ticketPath } from "../board.ts";
import type { Room } from "../rooms.ts";
import { Avatar, SystemMark } from "./Avatar.tsx";
import { avatarOf } from "../avatar.ts";
import { humanBubble } from "../style/tokens.ts";

/** The thread avatar's size: 20 px on a phone, 26 px from md up (the width the Messages page already switches at). */
const AVATAR_COL = "h-5 w-5 md:h-[26px] md:w-[26px]";

/** What a `propose-ticket` message needs to show what became of its ticket: the tickets, as the page reads them. */
export interface Proposals {
  tickets: Ticket[];
  rooms?: Room[];
}

/** A proposal's title, then its text: which ticket it is, in every state. */
function ProposalText({ body }: { body: { title: string; text?: unknown } }) {
  return (
    <div className="mt-1 space-y-1 text-sm [overflow-wrap:anywhere]">
      <p className="font-semibold">{body.title}</p>
      {typeof body.text === "string" && body.text && (
        <Folded>
          <p className="whitespace-pre-wrap">{body.text}</p>
        </Folded>
      )}
    </div>
  );
}

/** Whether a `proposed` reply only repeats what its proposal's bubble says: it is there, and the reply wrote the draft. */
function shownByProposal(m: Message, messages: Message[]): boolean {
  const b = m.body as { ticket?: unknown; outcome?: unknown } | null;
  return m.type === "proposed" && b?.outcome === "draft" && messages.some((p) => p.type === "propose-ticket" && !isRefused(p) && (p.body as { id?: unknown } | null)?.id === b.ticket);
}

/** Under a `propose-ticket`: Queue, Edit and Discard while its ticket is a draft; after, its state and a link to it. Edit goes to the draft's page, which opens in edit mode. */
function ProposalState({ m, all, proposals, dismissed }: { m: Message; all: Message[]; proposals: Proposals; dismissed?: boolean }) {
  const id = (m.body as { id?: unknown } | null)?.id;
  if (typeof id !== "string" || isRefused(m)) return null;
  const t = proposals.tickets.find((x) => x.ticket === id);
  // The ticket's file is gone: the reply that said it was written as a draft is the proof it was discarded.
  const written = all.some((r) => r.type === "proposed" && (r.body as { ticket?: unknown; outcome?: unknown } | null)?.ticket === id && (r.body as { outcome?: unknown }).outcome === "draft");
  if (!t && !written) return null;
  const title = t?.title || (typeof (m.body as { title?: unknown }).title === "string" ? (m.body as { title: string }).title : undefined) || id;
  const path = t ? ticketPath(t, proposals.rooms) : undefined;
  if (t?.state === "draft" && dismissed) return <p className="mt-2 text-sm text-muted">dismissed</p>;
  if (t?.state === "draft") return <div className="mt-2"><DraftActions ticket={t.ticket} edit={() => go(ticketPath(t, proposals.rooms, { edit: true }))} /></div>;
  return (
    <p className="mt-2 flex flex-wrap items-center gap-2 text-sm">
      <span className="chip">{t ? t.state : "discarded"}</span>
      {path && (
        <a
          href={pageHref(path)}
          onClick={(e) => {
            if (e.metaKey || e.ctrlKey || e.shiftKey || e.button !== 0) return;
            e.preventDefault();
            go(path);
          }}
        >
          {title}
        </a>
      )}
      {!t && <span className="text-muted">{title}</span>}
    </p>
  );
}

/** Under a worker's `ready-for-review`: Open the pull request and, when a lead has proposed a review, its verdict with a link that jumps to its card in the pane. */
function ReadyFor({ m, review }: { m: Message; review?: Review }) {
  const b = m.body as { pull_request?: unknown } | null;
  const url = safeUrl(b?.pull_request);
  if (!url && !review) return null;
  return (
    <p className="mt-2 flex flex-wrap items-center gap-x-3 gap-y-1 text-sm">
      {url && (
        <a href={url} target="_blank" rel="noopener noreferrer">
          Open the pull request
        </a>
      )}
      {review && (
        <span className="flex items-center gap-2">
          <VerdictChip verdict={review.verdict} />
          <a
            href={`#${review.id}`}
            onClick={(e) => {
              e.preventDefault();
              jumpTo({ id: review.id, kind: "review" });
            }}
          >
            The lead's proposed review
          </a>
        </span>
      )}
    </p>
  );
}

/** When a thread item happened, as the rail wants it, to show a day only when it changes. */
const atOf = (x?: ThreadItem): string | undefined => (x ? (x.kind === "event" ? x.row.at : x.m.at) : undefined);

function who(from: string): { name: string; side: "left" | "right" } {
  return { name: whoWord(from), side: from === "human" ? "right" : "left" };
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

function Val({ v, full }: { v: Value; full?: boolean }) {
  if (v.kind === "link") return <Link href={v.href}>{v.text}</Link>;
  if (v.kind === "mono") return <span className="font-mono">{v.text}</span>;
  if (v.kind === "long") return (full ? <>{v.text}</> : <Folded>{v.text}</Folded>);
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

/** A long text, folded to a few lines, with "show more" in place: the control shows only when something is folded away (measured after render and on resize). */
export function Folded({ children }: { children: ReactNode }) {
  const [open, setOpen] = useState(false);
  const [folds, setFolds] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const el = box.current;
    if (!el || open) return;
    const measure = () => setFolds(el.scrollHeight > el.clientHeight);
    measure();
    window.addEventListener("resize", measure);
    return () => window.removeEventListener("resize", measure);
  }, [open, children]);
  return (
    <>
      <div ref={box} className={cn(!open && "line-clamp-6")}>
        {children}
      </div>
      {(folds || open) && (
        <button type="button" className="mt-0.5 block text-xs text-muted underline" aria-expanded={open} onClick={() => setOpen(!open)}>
          {open ? "show less" : "show more"}
        </button>
      )}
    </>
  );
}

/** A body read through its type's schema: the headline, then the other fields as label and value. */
function Fields({ r, full }: { r: Read; full?: boolean }) {
  return (
    <>
      {r.headline && (
        <div className={cn("mt-1 whitespace-pre-wrap text-sm [overflow-wrap:anywhere]", r.bold && "font-semibold")}>
          <Val v={r.headline} full={full} />
        </div>
      )}
      {r.rows.length > 0 && (
        <dl className="mt-1 grid grid-cols-[auto_minmax(0,1fr)] gap-x-3 gap-y-0.5 text-sm">
          {r.rows.map((x) => (
            <Fragment key={x.label}>
              <dt className="text-muted">{x.label}</dt>
              <dd className="min-w-0 whitespace-pre-wrap [overflow-wrap:anywhere]">
                <Val v={x.value} full={full} />
              </dd>
            </Fragment>
          ))}
        </dl>
      )}
    </>
  );
}

export function Bubble({ continues, m, open, answer, note, ticket, types, reviews, all, proposals, dismissed, proposedReview }: { /** The same agent posted the message before this one, with nothing between: its avatar is not repeated, and its column stays empty. */ continues?: boolean; /** For a ready-for-review: the lead's proposed review of its pull request, whose card is in the pane. */ proposedReview?: Review;  dismissed?: boolean; proposals?: Proposals; m: Message; open: boolean; answer?: Answer; note?: string; ticket?: string; types?: Schemas; reviews?: ReviewPosting; /** The conversation, to know which proposal of a pull request is the latest. */ all?: Message[] }) {
  // A proposed review is its card, once, where it was posted.
  const review = asReview(m);
  if (review) return (
    <li data-msg={m.id} className="arrive">
      <ProposedReview review={review} id={m.id} from={whoWord(m.from)} posting={reviews ? postingFor(review, all ?? [m], reviews) : undefined} dismissed={dismissed} />
    </li>
  );
  const fields = read(m.body, types?.[m.type]);
  const refs = visibleRefs(m).filter((r) => !isOwnTicket(r, ticket));
  const { name, side } = who(m.from);
  const refused = isRefused(m);
  const glow = refused ? MEANING.refused.glow : open ? MEANING.question.glow : "transparent";
  return (
    <li data-msg={m.id} className={cn("arrive flex items-start gap-1.5 md:gap-2", side === "right" ? "justify-end" : "justify-start")}>
      {/* An agent's avatar is its own column to the left of the bubble, top-aligned with it; the human's bubble has none. */}
      {/* 26 px with an 8 px gap; 20 px with a 6 px gap on a phone (below md). One avatar per run: a message that continues a run keeps the column, empty. */}
      {side === "left" && (continues ? (avatarOf(m.from) || m.from === "system" ? <span aria-hidden className={AVATAR_COL} /> : null) : m.from === "system" ? <SystemMark size={26} className={AVATAR_COL} /> : <Avatar from={m.from} size={26} fallback={ticket} className={AVATAR_COL} />)}
      <article
        className={cn("glow min-w-0 max-w-[min(42rem,92%)] rounded-lg border px-3 py-2", side === "right" ? "" : "border-line bg-panel")}
        // Only the human's bubble is tinted (on the right); the agents' are the neutral panel.
        style={{ ["--glow" as string]: glow, ...(side === "right" && { backgroundColor: humanBubble.fill, borderColor: humanBubble.border }) }}
      >
        <header className="flex flex-wrap items-baseline gap-x-2 text-xs text-muted">
          <span className="font-semibold text-fg" title={endpointTitle(m.from)}>
            {name}
            {name === "system" && <span className="sr-only"> (regisseur, the control plane)</span>}
          </span>
          {toWord(m) && (
            <>
              <span aria-hidden>→</span>
              <span className="sr-only">to</span>
              <span>{toWord(m)}</span>
            </>
          )}
          <span className="chip !py-0">{typeWord(m)}</span>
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
          <Moment at={m.at} className="ml-auto font-mono" />
        </header>
        {/* Agent text, as text: no markup, no style. */}
        {m.type === "propose-ticket" && proposals && typeof (m.body as { title?: unknown } | null)?.title === "string" ? (
          <ProposalText body={m.body as { title: string; text?: unknown }} />
        ) : fields && (fields.headline || fields.rows.length > 0) ? <Fields r={fields} full={m.type === "task"} /> : <p className="mt-1 whitespace-pre-wrap text-sm [overflow-wrap:anywhere]">{bodyText(m)}</p>}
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
        {m.type === "ready-for-review" && <ReadyFor m={m} review={proposedReview} />}
        {m.type === "propose-ticket" && proposals && <ProposalState m={m} all={all ?? [m]} proposals={proposals} dismissed={dismissed} />}
        {open && answer && <AnswerBox send={(text) => answer(m, text)} draftKey={answerKey(m.id)} />}
      </article>
    </li>
  );
}

/** Whether the item before is a message from the same sender: a run ends at anyone else, or at an event line. */
export function continues(items: ThreadItem[], i: number): boolean {
  const p = items[i - 1];
  const x = items[i];
  return !!p && p.kind === "message" && x.kind === "message" && p.m.from === x.m.from && !asReview(p.m);
}

/** How far from the bottom (px) still counts as at the bottom. */
const STICK_PX = 8;

/** `ticket`: the ticket this is the conversation of; a ref to its own page isn't shown. */
export function Chat({ messages, events, answer, answerOn, className, ticket, types, reviews, proposals, dismissed, proposedReviews }: { /** By the id of a ready-for-review: the lead's proposed review of its pull request, whose card is elsewhere. */ proposedReviews?: ReadonlyMap<string, Review>; /** The ids of the proposals the human dismissed. */ dismissed?: ReadonlySet<string>; proposals?: Proposals; messages: Message[]; events?: TicketEvent[]; answer?: Answer; /** The one question that gets the answer box; without it, every open question has one. */ answerOn?: string; className?: string; ticket?: string; types?: Schemas; /** What a proposed review needs to be posted through regisseur; without it, it is copied. */ reviews?: ReviewPosting }) {
  const fetched = useTypes().data?.types;
  const schemas = types ?? fetched;
  const open = openQuestions(messages);
  const ids = new Set(messages.map((m) => m.id));
  const box = useRef<HTMLDivElement>(null);
  // Whether the reader is at the bottom (or hasn't scrolled): only then does a new item pull them down. Opens at the newest.
  const atBottom = useRef(true);
  const items = useMemo(() => threadItems(proposals ? messages.filter((m) => !shownByProposal(m, messages)) : messages, events), [messages, events, proposals]);
  const n = items.length;
  useLayoutEffect(() => {
    const el = box.current;
    if (el && atBottom.current) el.scrollTop = el.scrollHeight;
  }, [n]);
  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const onScroll = () => void (atBottom.current = el.scrollHeight - el.scrollTop - el.clientHeight <= STICK_PX);
    el.addEventListener("scroll", onScroll, { passive: true });
    return () => el.removeEventListener("scroll", onScroll);
  }, [n > 0]);
  if (n === 0) return <p className="p-4 text-sm text-muted">No messages for this ticket yet.</p>;
  return (
    <Scroll viewport={box} className={className ?? "h-[60vh] min-h-72"}>
      <ol className="space-y-3 p-3" aria-label="Conversation">
        {items.map((x, i) =>
          x.kind === "event" ? (
            <li key={`e-${x.row.key}`} data-event={x.row.key}>
              <Rail label="Event">
                <EventRow row={x.row} prevAt={atOf(items[i - 1])} />
              </Rail>
            </li>
          ) : (
            <Bubble key={x.m.id} m={x.m} open={open.has(x.m.id)} answer={answerOn === undefined || answerOn === x.m.id ? answer : undefined} note={noteOf(x.m, ids)} ticket={ticket} types={schemas} reviews={reviews} all={messages} proposals={proposals} dismissed={dismissed?.has(x.m.id)} proposedReview={proposedReviews?.get(x.m.id)} continues={continues(items, i)} />
          ),
        )}
      </ol>
    </Scroll>
  );
}
