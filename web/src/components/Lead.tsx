import { useId, useState } from "react";
import { type Message, type Ticket, type TicketList } from "../model.ts";
import { FEW_DRAFTS, startBody } from "../lead.ts";
import { ApiError } from "../model.ts";
import { WriteError, useDraft } from "./Actions.tsx";
import { go, pageHref } from "../route.ts";
import { latestReview } from "../review.ts";
import { VerdictChip } from "./Review.tsx";
import { ticketPath } from "../board.ts";
import type { Room } from "../rooms.ts";

type Choices = TicketList["choices"];

/** With no lead: one box, and Start. `start` resolves when the ticket is written and queued. `role` is the role it starts when the instance has several that deliver messages; then the box is named for it. */
export function LeadStart({ choices, start, starting, role }: { choices: Choices; start: (body: NonNullable<ReturnType<typeof startBody>>) => Promise<void>; starting?: boolean; role?: string }) {
  const [text, setText, clearText] = useDraft(role ? `lead-start-${role}` : "lead-start");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<ApiError>();
  const id = role ? `lead-start-${role}` : "lead-start";
  const body = startBody(text, choices, new Date(), role);
  const noRole = choices !== undefined && !choices.roles.some((r) => r.delivers === "messages");
  const submit = async () => {
    if (!body || busy) return;
    setBusy(true);
    setError(undefined);
    try {
      await start(body);
      clearText();
    } catch (e) {
      setError(e instanceof ApiError ? e : new ApiError(e instanceof Error ? e.message : String(e)));
    } finally {
      setBusy(false);
    }
  };
  if (starting) return <p role="status" className="panel p-4 text-muted">Starting {role ? `the ${role}` : "the lead"}…</p>;
  return (
    <form
      className="panel max-w-2xl space-y-2 p-4"
      aria-label={role ? `Start the ${role}` : "Start a lead"}
      onSubmit={(e) => {
        e.preventDefault();
        void submit();
      }}
    >
      <label className="block text-lg font-semibold" htmlFor={id}>
        {role ? `${role}: what do you want to work on?` : "What do you want to work on?"}
      </label>
      <textarea
        id={id}
        className="w-full rounded-md border border-line bg-raised p-2 text-sm text-fg"
        rows={5}
        value={text}
        disabled={busy}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
            e.preventDefault();
            void submit();
          }
        }}
      />
      {noRole && <p className="text-sm text-muted">This instance has no role that delivers messages, so there is no lead to start.</p>}
      {error && <WriteError error={error} />}
      <button type="submit" className="btn" disabled={!body || busy}>
        {busy ? "Starting…" : "Start"}
      </button>
    </form>
  );
}

/** The tickets this lead proposed, drafts first: title, state and a link to the ticket's page (a draft's has Queue, Edit and Discard). */
export function LeadDrafts({ drafts, messages = [], rooms }: { drafts: Ticket[]; slots?: TicketList["slots"]; queue?: string[]; messages?: Message[]; rooms?: Room[] }) {
  const h = useId();
  return (
    <section aria-labelledby={h} className="panel min-w-0 space-y-2 p-3">
      <h3 id={h} className="text-lg font-semibold">
        Tickets it proposed{drafts.length > FEW_DRAFTS && <span className="ml-2 text-sm font-normal text-muted">({drafts.length})</span>}
      </h3>
      {drafts.length === 0 ? (
        <p className="text-sm text-muted">None yet. When it proposes a ticket, the draft is here to read, queue, edit or discard.</p>
      ) : (
        <ul className="space-y-3">
          {drafts.map((d) => (
            <li key={d.ticket} className="min-w-0 text-sm [overflow-wrap:anywhere]">
              <div className="flex flex-wrap items-start justify-between gap-2">
                <a
                  href={pageHref(ticketPath(d, rooms))}
                  onClick={(e) => {
                    if (e.metaKey || e.ctrlKey || e.shiftKey || e.button !== 0) return;
                    e.preventDefault();
                    go(ticketPath(d, rooms));
                  }}
                >
                  {d.title || d.ticket}
                </a>
                <span className="chip">{d.state}</span>
              </div>
              <p className="font-mono text-xs text-muted">{d.ticket}</p>
              <ReviewLine ticket={d} messages={messages} rooms={rooms} />
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

/** Under a ticket in review, the lead's proposed review: its verdict, and a link to the ticket's page where it is shown in full. */
function ReviewLine({ ticket, messages, rooms }: { ticket: Ticket; messages: Message[]; rooms?: Room[] }) {
  const r = latestReview(messages, ticket);
  if (!r) return null;
  return (
    <p className="mt-1 flex flex-wrap items-center gap-2 text-xs">
      <span className="text-muted">review proposed</span>
      <VerdictChip verdict={r.verdict} />
      <a
        href={pageHref(ticketPath(ticket, rooms))}
        onClick={(e) => {
          if (e.metaKey || e.ctrlKey || e.shiftKey || e.button !== 0) return;
          e.preventDefault();
          go(ticketPath(ticket, rooms));
        }}
      >
        read it and open the pull request
      </a>
    </p>
  );
}
