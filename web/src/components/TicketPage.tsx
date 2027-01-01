import { useState } from "react";
import { RoleName } from "../roleColor.tsx";
import { useTicket } from "../hooks.ts";
import { isDraft, proposedBy, scheduleOf, taskUrl, type Ticket, type TicketList } from "../model.ts";
import { queuePlace } from "../board.ts";
import { Markdown } from "../markdown.tsx";
import * as write from "../write.ts";
import { go, pageHref, replace } from "../route.ts";
import { StopButton } from "./Actions.tsx";
import { DraftActions, MadeBy, WaitReason } from "./Tickets.tsx";
import { TicketForm, keptFields } from "./NewTicket.tsx";

function AppLink({ to, children, className }: { to: string; children: React.ReactNode; className?: string }) {
  return (
    <a
      href={pageHref(to)}
      className={className}
      onClick={(e) => {
        if (e.metaKey || e.ctrlKey || e.shiftKey || e.button !== 0) return;
        e.preventDefault();
        go(to);
      }}
    >
      {children}
    </a>
  );
}

/**
 * A ticket that hasn't started, as a document (docs/design/conversations.md): one readable column in the
 * Tickets tab. Title, facts, the actions, the text. Edit turns the page into the form, in place; `?edit`
 * opens it editing. No timeline, agents or messages: it has none yet.
 */
export function TicketPage({ ticket, list, loading, read }: { ticket?: Ticket; list?: TicketList; loading?: boolean; /** Opened from a conversation (`?read`): read-only, with the text the full ticket has, and back goes to the conversation. */ read?: { text?: string } }) {
  const [editing, setEditing] = useState(() => !read && (typeof location !== "undefined" && new URLSearchParams(location.search).has("edit")) || (!!ticket && keptFields(ticket.ticket) !== undefined));
  const stopEditing = () => {
    setEditing(false);
    if (location.search) replace(location.pathname);
  };
  const back = read && ticket ? (
    <AppLink to={`/messages/${encodeURIComponent(ticket.ticket)}`} className="text-sm">
      ← back to the conversation
    </AppLink>
  ) : (
    <AppLink to="/tickets" className="text-sm">
      ← Tickets
    </AppLink>
  );
  if (!ticket) {
    return (
      <section aria-label="Ticket" className="max-w-prose space-y-3">
        {back}
        <p className="text-muted">{loading ? "Loading…" : "No such ticket."}</p>
      </section>
    );
  }
  const draft = isDraft(ticket);
  const by = proposedBy(ticket);
  const file = taskUrl(list?.work ?? ticket.work, ticket.ticket);
  const place = ticket.state === "queued" ? queuePlace(ticket.ticket, list?.queue) : undefined;
  if (editing && draft && !read) {
    return (
      <section aria-label="Ticket" className="max-w-prose space-y-3">
        {back}
        <TicketForm choices={list?.choices} draft={ticket} done={stopEditing} cancel={stopEditing} />
      </section>
    );
  }
  return (
    <section aria-label="Ticket" className="max-w-prose min-w-0 space-y-3">
      {back}
      <header className="space-y-1">
        <h2 className="text-xl font-semibold [overflow-wrap:anywhere]">{ticket.title || ticket.ticket}</h2>
        <p className="flex flex-wrap items-center gap-x-2 gap-y-1 text-sm text-muted">
          <span className="font-mono">{ticket.ticket}</span>
          {ticket.role && <RoleName role={ticket.role} className="chip" />}
          <span className="chip">{ticket.state}</span>
        </p>
        <p className="flex flex-wrap items-center gap-x-3 gap-y-1 text-sm text-muted" aria-label="Facts">
          {ticket.repo && <span>repo <span className="font-mono">{ticket.repo}</span></span>}
          {by && scheduleOf(ticket) ? (
            <span>
              <MadeBy name={scheduleOf(ticket)!} />
            </span>
          ) : by && (
            <span>
              proposed by <span className="font-mono">{by.by}</span>
              {by.on && (
                <>
                  {", on "}
                  <AppLink to={`/messages/${encodeURIComponent(by.on)}`} className="font-mono">
                    {by.on}
                  </AppLink>
                </>
              )}
            </span>
          )}
          {place && <span>{place}</span>}
          {ticket.state === "queued" && <WaitReason t={ticket} cap={list?.slots?.max} />}
        </p>
      </header>
      {read ? null : draft ? (
        <DraftActions ticket={ticket.ticket} edit={() => setEditing(true)} discarded={() => go("/tickets")} />
      ) : ticket.state === "queued" ? (
        <StopButton ticket={ticket.ticket} stop={async () => void (await write.stop(ticket.ticket))} />
      ) : null}
      {(ticket.text ?? read?.text) !== undefined ? (
        <div aria-label="The ticket's text">
          <Markdown text={(ticket.text ?? read?.text)!} />
        </div>
      ) : (
        // regisseur sends the text of a draft only: for the others, the file in the work repo has it.
        <p className="text-sm text-muted">
          {file ? (
            <>
              Its text is in <a href={file}>the ticket's file</a>.
            </>
          ) : (
            "Its text isn't shown here."
          )}
        </p>
      )}
    </section>
  );
}

/** A ticket read full-window from its conversation, in any state: the page's document, with the text `show` sends for every ticket. */
export function ReadTicket({ ticket, list, loading, tick }: { ticket?: Ticket; list?: TicketList; loading?: boolean; tick: number }) {
  const one = useTicket(ticket?.ticket ?? "", tick);
  return <TicketPage ticket={ticket} list={list} loading={loading} read={{ text: one.data?.ticket.text }} />;
}
