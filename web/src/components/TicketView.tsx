import { useMemo, useState } from "react";
import { useEvents, useTicket, type Live } from "../hooks.ts";
import { isDraft, isFinished, waitOf, type Ticket } from "../model.ts";
import { useConversation } from "./useConversation.ts";
import * as write from "../write.ts";
import type { Choices } from "../ticketForm.ts";
import { AskUnder, StopButton } from "./Actions.tsx";
import { Badge, Link, Notice } from "./ui.tsx";
import { AgentLine, DraftActions, ProposedBy, WaitReason } from "./Tickets.tsx";
import { TicketForm, keptFields } from "./NewTicket.tsx";
import { Markdown } from "../markdown.tsx";
import { Chat } from "./Chat.tsx";
import { ProposedReview } from "./Review.tsx";
import { latestReview } from "../review.ts";
import { Timeline } from "./Timeline.tsx";
import { prLabel } from "../metrics.ts";
import { withRoomWaits } from "../rooms.ts";
import { go, pageHref } from "../route.ts";
import { isLeadTicket, leadProposed } from "../lead.ts";
import { LeadDrafts } from "./Lead.tsx";

/** What the header offers: a draft's Queue, Edit and Discard; Stop for any other ticket that isn't finished. */
export function TicketActions({ ticket, choices }: { ticket: Ticket; choices?: Choices }) {
  // The Tickets page's Edit opens this view with ?edit.
  const [editing, setEditing] = useState(() => (typeof location !== "undefined" && new URLSearchParams(location.search).has("edit")) || keptFields(ticket.ticket) !== undefined);
  const stop = () => {
    setEditing(false);
    if (location.search) history.replaceState(null, "", location.pathname);
  };
  return (
    <div className="mt-3 space-y-2">
      {isDraft(ticket) ? (
        editing ? (
          <TicketForm choices={choices} draft={ticket} done={stop} cancel={stop} />
        ) : (
          <>
            <div className="max-w-prose" aria-label="The draft's text">
              <Markdown text={ticket.text ?? ""} />
            </div>
            <DraftActions ticket={ticket.ticket} edit={() => setEditing(true)} discarded={() => go("/tickets")} />
          </>
        )
      ) : (
        <StopButton ticket={ticket.ticket} stop={async () => void (await write.stop(ticket.ticket))} />
      )}
    </div>
  );
}

/** The agents of a ticket, as a section under its Timeline; nothing when it has none. */
export function TicketAgents({ ticket, hosts = 1 }: { ticket?: Ticket; hosts?: number }) {
  const agents = ticket?.agents ?? [];
  if (agents.length === 0) return null;
  return (
    <section aria-labelledby="agents-h" className="panel space-y-2 p-3">
      <h3 id="agents-h" className="text-lg font-semibold">
        Agents
      </h3>
      {agents.map((a) => (
        <AgentLine key={a.vm} a={a} showHost={hosts > 1} />
      ))}
      {agents.some((a) => waitOf(a)?.kind === "question") && <Badge kind="question" />}
      {!agents.some((a) => waitOf(a)?.kind === "question") && agents.some((a) => waitOf(a)?.kind === "review") && <Badge kind="review" />}
    </section>
  );
}

export function TicketView({ id, live, choices, cap, hosts = 1, tickets }: { id: string; live: Live; choices?: Choices; cap?: number | null; hosts?: number; tickets?: Ticket[] }) {
  const t = useTicket(id, live.ticks.regisseur);
  const timeline = useEvents(id, live.ticks.regisseur);
  const { msgs, all, answer, ask, room, rooms } = useConversation(id, t.data?.ticket, live);
  // What its room waits on counts as the agent waiting, as a direct question does.
  const ticket = useMemo(() => (t.data?.ticket ? withRoomWaits([t.data.ticket], rooms)[0] : undefined), [t.data?.ticket, rooms]);
  const review = ticket ? latestReview(all, ticket) : undefined;

  return (
    <div className="space-y-4">
      <a
        href={pageHref("/tickets")}
        onClick={(e) => {
          e.preventDefault();
          go("/tickets");
        }}
        className="text-sm"
      >
        ← all tickets
      </a>
      {t.error && (
        <Notice kind={t.error.available ? "refused" : "blocked"} title={t.error.tool ? `${t.error.tool}: ${t.error.message}` : t.error.message}>
          {ticket ? "Showing what was last seen." : "Retrying."}
        </Notice>
      )}
      {ticket && (
        <header className="panel min-w-0 p-4">
          <div className="flex flex-wrap items-baseline justify-between gap-2">
            <h2 className="text-xl font-semibold">
              <span className="font-mono">{ticket.ticket}</span>
              {ticket.title && <span className="ml-3 font-normal">{ticket.title}</span>}
            </h2>
            <span className="flex items-center gap-2">
              <WaitReason t={ticket} cap={cap} />
              <span className="chip">{ticket.state}</span>
            </span>
          </div>
          {ticket.reason && <p className="mt-1 text-sm text-muted">{ticket.reason}</p>}
          <ProposedBy t={ticket} />
          {ticket.pull_request && (
            <p className="mt-1 text-sm">
              pull request: <Link href={ticket.pull_request}>{prLabel(ticket.pull_request)}</Link>
            </p>
          )}
          {!isFinished(ticket) && !ticket.error && (
            <TicketActions ticket={ticket} choices={choices} />
          )}
        </header>
      )}
      {review && <ProposedReview review={review} />}
      <div className="grid grid-cols-[minmax(0,1fr)] gap-4 lg:grid-cols-[minmax(0,2fr)_minmax(0,1fr)]">
        <section aria-labelledby="chat-h" className="space-y-2">
          <h3 id="chat-h" className="text-lg font-semibold">
            Conversation
          </h3>
          {msgs.error && (
            <Notice kind={msgs.error.available ? "refused" : "blocked"} title={`${msgs.error.tool ?? "messages"} is ${msgs.error.available ? "failing" : "down"}`}>
              {msgs.error.message}. The rest of the page keeps working.
            </Notice>
          )}
          {msgs.loading && !msgs.data && <p className="text-muted">Loading…</p>}
          {msgs.data && msgs.complete === false && (
            <p className="text-xs text-muted">The record is long: only the oldest part of it was searched.</p>
          )}
          {msgs.data && <Chat messages={all} ticket={id} answer={ticket && !isFinished(ticket) ? answer : undefined} />}
          {msgs.data && <AskUnder ticket={ticket} ask={ask} room={!!room} />}
        </section>
        <div className="min-w-0 space-y-4">
        <section aria-labelledby="timeline-h" className="space-y-2">
          <h3 id="timeline-h" className="text-lg font-semibold">
            Timeline
          </h3>
          {timeline.error && (
            <Notice kind={timeline.error.available ? "refused" : "blocked"} title={`${timeline.error.tool ?? "timeline"} is ${timeline.error.available ? "failing" : "down"}`}>
              {timeline.error.message}. The rest of the page keeps working.
            </Notice>
          )}
          {timeline.loading && !timeline.data && <p className="text-muted">Loading…</p>}
          {timeline.data && <Timeline events={timeline.data.events} pullRequest={ticket?.pull_request} finished={ticket ? isFinished(ticket) : false} truncated={timeline.data.truncated} />}
        </section>
        <TicketAgents ticket={ticket} hosts={hosts} />
        {ticket && tickets && isLeadTicket(ticket, choices) && <LeadDrafts drafts={leadProposed(tickets, ticket)} messages={all} />}
        </div>
      </div>
    </div>
  );
}
