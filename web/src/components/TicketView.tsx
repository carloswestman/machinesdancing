import * as Tabs from "@radix-ui/react-tabs";
import { useCallback, useMemo, useState } from "react";
import { useEvents, useMessages, useTicket, type Live } from "../hooks.ts";
import { askable, endpoints, isDraft, isFinished, mergeMessages, related, type Message, type Ticket } from "../model.ts";
import * as write from "../write.ts";
import type { Choices } from "../ticketForm.ts";
import { AskUnder, StopButton } from "./Actions.tsx";
import { Badge, Link, Notice, cn } from "./ui.tsx";
import { AgentLine, DraftActions, ProposedBy } from "./Tickets.tsx";
import { TicketForm } from "./NewTicket.tsx";
import { Markdown } from "../markdown.tsx";
import { Chat } from "./Chat.tsx";
import { Timeline } from "./Timeline.tsx";
import { Feed } from "./Feed.tsx";
import { prLabel } from "../metrics.ts";
import { go } from "../route.ts";

const tab = cn(
  "border-b-2 border-transparent px-3 py-1.5 text-sm text-muted",
  "data-[state=active]:border-active data-[state=active]:text-fg",
);

/** What the header offers: a draft's Queue, Edit and Discard; Stop for any other ticket that isn't finished. */
export function TicketActions({ ticket, choices }: { ticket: Ticket; choices?: Choices }) {
  // The Tickets page's Edit opens this view with ?edit.
  const [editing, setEditing] = useState(() => typeof location !== "undefined" && new URLSearchParams(location.search).has("edit"));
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

export function TicketView({ id, live, choices }: { id: string; live: Live; choices?: Choices }) {
  const t = useTicket(id, live.ticks.regisseur);
  const msgs = useMessages(id, live.ticks.mime);
  const timeline = useEvents(id, live.ticks.regisseur);
  const ticket = t.data?.ticket;
  // What this page sent, shown at once as the human's; the record's own line replaces it (same id).
  const [sent, setSent] = useState<Message[]>([]);
  const answer = useCallback(
    async (q: Message, text: string) => {
      const r = await write.answer(id, q.id, text);
      setSent((s) => [...s, { id: r.id, at: new Date().toISOString(), from: "human", to: q.from, type: "answer", refs: [q.id], body: { text } }]);
    },
    [id],
  );
  const ask = useCallback(
    async (text: string, to?: string) => {
      const r = await write.note(id, text, to);
      const target = to ?? (ticket ? askable(ticket)[0] : undefined);
      setSent((s) => [...s, { id: r.id, at: new Date().toISOString(), from: "human", to: target, type: "note", body: { text } }]);
    },
    [id, ticket],
  );
  const all = useMemo<Message[]>(() => {
    const fetched = mergeMessages(msgs.data ?? [], sent);
    const ends = ticket ? endpoints(ticket, fetched, live.mime) : new Set<string>();
    const streamed = ticket ? live.mime.filter((m) => related(m, ticket, ends)) : [];
    return mergeMessages(fetched, streamed);
  }, [msgs.data, sent, live.mime, ticket]);
  const events = live.feed.filter((f) => f.ticket === id);

  return (
    <div className="space-y-4">
      <a
        href="/tickets"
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
            <span className="chip">{ticket.state}</span>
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
          {msgs.data && <Chat messages={all} answer={ticket && !isFinished(ticket) ? answer : undefined} />}
          {msgs.data && <AskUnder ticket={ticket} ask={ask} />}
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
        <Tabs.Root defaultValue="agents" className="space-y-2">
          <Tabs.List className="flex border-b border-line" aria-label="Ticket details">
            <Tabs.Trigger value="agents" className={tab}>
              Agents
            </Tabs.Trigger>
            <Tabs.Trigger value="events" className={tab}>
              Events
            </Tabs.Trigger>
          </Tabs.List>
          <Tabs.Content value="agents" className="panel space-y-2 p-3">
            {(ticket?.agents ?? []).map((a) => (
              <AgentLine key={a.vm} a={a} />
            ))}
            {ticket && (ticket.agents ?? []).length === 0 && <p className="text-sm text-muted">No agent is running for it.</p>}
            {ticket?.agents?.some((a) => a.waiting_for_answer) && <Badge kind="question" />}
          </Tabs.Content>
          <Tabs.Content value="events">
            <Feed items={events} empty="No events for this ticket since this page was opened." className="h-72" />
          </Tabs.Content>
        </Tabs.Root>
        </div>
      </div>
    </div>
  );
}
