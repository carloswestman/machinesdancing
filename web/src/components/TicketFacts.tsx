import { waitOf, type Ticket } from "../model.ts";
import * as write from "../write.ts";
import type { Choices } from "../ticketForm.ts";
import { StopButton } from "./Actions.tsx";
import { Badge } from "./ui.tsx";
import { AgentLine } from "./Tickets.tsx";
import { Folded } from "./Chat.tsx";
import { Markdown } from "../markdown.tsx";

/** What the conversation's side pane offers: Stop for a ticket that isn't finished. */
export function TicketActions({ ticket }: { ticket: Ticket; choices?: Choices }) {
  return (
    <div className="mt-3 space-y-2">
      <StopButton ticket={ticket.ticket} stop={async () => void (await write.stop(ticket.ticket))} />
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

/** The ticket's text, as the facts pane's first section, folded to a few lines; nothing when it has none. */
export function TicketText({ text }: { text?: string }) {
  if (!text?.trim()) return null;
  return (
    <section aria-labelledby="ticket-text-h" className="panel space-y-2 p-3">
      <h3 id="ticket-text-h" className="text-lg font-semibold">
        Ticket
      </h3>
      <Folded>
        <Markdown text={text} className="prose-sm prose-headings:mb-1 prose-headings:mt-2 prose-headings:text-sm prose-headings:font-semibold" />
      </Folded>
    </section>
  );
}
