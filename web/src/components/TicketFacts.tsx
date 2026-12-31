import { useState } from "react";
import { isDraft, waitOf, type Ticket } from "../model.ts";
import * as write from "../write.ts";
import type { Choices } from "../ticketForm.ts";
import { StopButton } from "./Actions.tsx";
import { Badge } from "./ui.tsx";
import { AgentLine, DraftActions } from "./Tickets.tsx";
import { TicketForm, keptFields } from "./NewTicket.tsx";
import { Markdown } from "../markdown.tsx";
import { go } from "../route.ts";

/** What the header offers: a draft's Queue, Edit and Discard; Stop for any other ticket that isn't finished. */
export function TicketActions({ ticket, choices }: { ticket: Ticket; choices?: Choices }) {
  // The board's Edit opens the conversation with ?edit.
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
