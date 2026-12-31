import { useId, useState } from "react";
import { type Live, type Loaded } from "../hooks.ts";
import { askable, isFinished, type Message, type Ticket, type TicketList } from "../model.ts";
import { FEW_DRAFTS, leadProposed, leadLine, leadRoles, leadStatus, runningLead, slotLine, startBody } from "../lead.ts";
import * as write from "../write.ts";
import { ApiError } from "../model.ts";
import { AskBox, StopButton, WriteError, useDraft } from "./Actions.tsx";
import { Chat, type Answer } from "./Chat.tsx";
import { Notice } from "./ui.tsx";
import { useConversation } from "./useConversation.ts";
import { noteKey } from "../drafts.ts";
import { go, pageHref } from "../route.ts";
import { latestReview } from "../review.ts";
import { VerdictChip } from "./Review.tsx";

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
export function LeadDrafts({ drafts, messages = [] }: { drafts: Ticket[]; slots?: TicketList["slots"]; queue?: string[]; messages?: Message[] }) {
  const h = useId();
  return (
    <section aria-labelledby={h} className="min-w-0 space-y-2">
      <h3 id={h} className="text-lg font-semibold">
        Tickets it proposed{drafts.length > FEW_DRAFTS && <span className="ml-2 text-sm font-normal text-muted">({drafts.length})</span>}
      </h3>
      {drafts.length === 0 ? (
        <p className="text-sm text-muted">None yet. When it proposes a ticket, the draft is here to read, queue, edit or discard.</p>
      ) : (
        <ul className="space-y-2">
          {drafts.map((d) => (
            <li key={d.ticket} className="panel min-w-0 p-3 text-sm [overflow-wrap:anywhere]">
              <div className="flex flex-wrap items-start justify-between gap-2">
                <a
                  href={pageHref(`/tickets/${encodeURIComponent(d.ticket)}`)}
                  onClick={(e) => {
                    if (e.metaKey || e.ctrlKey || e.shiftKey || e.button !== 0) return;
                    e.preventDefault();
                    go(`/tickets/${encodeURIComponent(d.ticket)}`);
                  }}
                >
                  {d.title || d.ticket}
                </a>
                <span className="chip">{d.state}</span>
              </div>
              <p className="font-mono text-xs text-muted">{d.ticket}</p>
              <ReviewLine ticket={d} messages={messages} />
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

/** Under a ticket in review, the lead's proposed review: its verdict, and a link to the ticket's page where it is shown in full. */
function ReviewLine({ ticket, messages }: { ticket: Ticket; messages: Message[] }) {
  const r = latestReview(messages, ticket);
  if (!r) return null;
  return (
    <p className="mt-1 flex flex-wrap items-center gap-2 text-xs">
      <span className="text-muted">review proposed</span>
      <VerdictChip verdict={r.verdict} />
      <a
        href={pageHref(`/tickets/${encodeURIComponent(ticket.ticket)}`)}
        onClick={(e) => {
          if (e.metaKey || e.ctrlKey || e.shiftKey || e.button !== 0) return;
          e.preventDefault();
          go(`/tickets/${encodeURIComponent(ticket.ticket)}`);
        }}
      >
        read it and open the pull request
      </a>
    </p>
  );
}

/** A running lead: its state under the title, the Conversation, the note box, the drafts beside it, and Close. */
export function LeadRunning({ lead, drafts, slots, queue, messages, notice, answer, ask, stop, name = "lead" }: { name?: string; lead: Ticket; drafts: Ticket[]; slots?: TicketList["slots"]; queue?: string[]; messages?: Message[]; notice?: React.ReactNode; answer?: Answer; ask?: (text: string, to?: string) => Promise<void>; stop: () => Promise<void> }) {
  const status = leadStatus(lead);
  const agents = askable(lead);
  const slot = slotLine(slots, queue);
  const chat = useId();
  return (
    <div className="space-y-4">
      <header className="min-w-0 space-y-1">
        <div className="flex flex-wrap items-baseline justify-between gap-2">
          <h2 className="min-w-0 text-xl font-semibold [overflow-wrap:anywhere]">{lead.title || lead.ticket}</h2>
          <StopButton ticket={lead.ticket} stop={stop} close />
        </div>
        <p className="text-sm text-muted" role="status">
          {leadLine(lead)}
        </p>
        {slot && (
          <p className="min-h-10 text-sm text-muted sm:min-h-5" role="status">
            {slot}
          </p>
        )}
      </header>
      <div className="grid grid-cols-[minmax(0,1fr)] items-start gap-4 md:grid-cols-[minmax(0,2fr)_minmax(0,1fr)]">
        <section aria-labelledby={chat} className="min-w-0 space-y-2">
          <h3 id={chat} className="sr-only">
            Conversation
          </h3>
          {notice}
          {messages ? <Chat messages={messages} answer={answer} ticket={lead.ticket} className="h-[60vh] min-h-72 md:h-[calc(100vh-22rem)]" /> : !notice && <p className="text-muted">Loading…</p>}
          <AskBox send={ask ?? (async () => {})} draftKey={noteKey(lead.ticket, "lead")} agents={agents} label={`Write to the ${name}`} disabled={!ask || agents.length === 0 || status === "starting"} />
          {agents.length === 0 && <p className="text-sm text-muted">The {name} has no VM yet: a note can be sent once it starts.</p>}
        </section>
        <LeadDrafts drafts={drafts} messages={messages} />
      </div>
    </div>
  );
}

/** One messages role's panel: its running conversation, or a Start for it. `named` is set when the instance has several such roles, so each says which it is. */
function LeadPanel({ role, named, live, list }: { role?: string; named: boolean; live: Live; list: Loaded<TicketList> }) {
  const tickets = list.data?.tickets ?? [];
  const lead = runningLead(tickets, list.data?.choices, role);
  // The ticket that Start just wrote: "Starting the lead…" until the list brings it, and no more once it is finished.
  const [started, setStarted] = useState<string>();
  const { msgs, all, answer, ask } = useConversation(lead?.ticket ?? "", lead, live);
  const start = async (b: NonNullable<ReturnType<typeof startBody>>) => {
    await write.writeTicket(b);
    setStarted(b.id);
  };
  const name = named ? role : undefined;
  const body = !lead ? (
    <LeadStart choices={list.data?.choices} start={start} role={name} starting={started !== undefined && !tickets.some((t) => t.ticket === started && isFinished(t))} />
  ) : (
    <LeadRunning
      name={name}
      lead={lead}
      drafts={leadProposed(tickets, lead)}
      slots={list.data?.slots}
      queue={list.data?.queue}
      ask={ask}
      stop={async () => void (await write.stop(lead.ticket))}
      messages={msgs.data ? all : undefined}
      answer={answer}
      notice={
        msgs.error && (
          <Notice kind={msgs.error.available ? "refused" : "blocked"} title={`${msgs.error.tool ?? "messages"} is ${msgs.error.available ? "failing" : "down"}`}>
            {msgs.error.message}. The rest of the page keeps working.
          </Notice>
        )
      }
    />
  );
  return named ? (
    <section aria-label={role} className="space-y-3">
      <h3 className="text-lg font-semibold">{role}</h3>
      {body}
    </section>
  ) : (
    body
  );
}

/** The Lead tab: a panel for each role that delivers messages (with one, as it always was). */
export function LeadPage({ live, list }: { live: Live; list: Loaded<TicketList> }) {
  const roles = leadRoles(list.data?.choices);
  return (
    <section aria-labelledby="lead-h" className="space-y-4">
      <h2 id="lead-h" className="sr-only">
        Lead
      </h2>
      {list.error && !list.data && (
        <Notice kind="refused" title="Tickets can't be read">
          {list.error.message}. Retrying.
        </Notice>
      )}
      {roles.length > 1 ? roles.map((r) => <LeadPanel key={r} role={r} named live={live} list={list} />) : <LeadPanel role={roles[0]} named={false} live={live} list={list} />}
    </section>
  );
}
