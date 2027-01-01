// What scripts/needs.test.ts builds: the conversation's thread and right pane, as Messages puts them together, and a ticket read full-window.
import { act, useMemo, useState } from "react";
import { createRoot } from "react-dom/client";
import { Chat } from "../src/components/Chat.tsx";
import { Facts } from "../src/components/Messages.tsx";
import { TicketPage } from "../src/components/TicketPage.tsx";
import { dismissedOf, needsYou } from "../src/needs.ts";
import type { Message, Ticket } from "../src/model.ts";
import type { Conversation } from "../src/rooms.ts";

export { act };

interface Props {
  ticket: Ticket;
  tickets: Ticket[];
  messages: Message[];
  events?: never[];
  /** What the page sends to dismiss a proposal; it rejects with regisseur's reason. */
  dismiss: (ticket: string, message: string) => Promise<void>;
  answer?: (q: Message, text: string) => Promise<void>;
}

function Conv({ ticket, tickets, messages, dismiss, answer }: Props) {
  const [here, setHere] = useState<ReadonlySet<string>>(new Set());
  const dismissed = useMemo(() => dismissedOf([], here), [here]);
  const needs = needsYou(messages, { ticket, dismissed, tickets });
  const conv: Conversation = { key: ticket.ticket, id: ticket.ticket, title: ticket.title ?? ticket.ticket, ticket, waiting: needs.length > 0, closed: false };
  return (
    <div>
      <Chat messages={messages} ticket={ticket.ticket} proposals={{ tickets }} answer={answer} dismissed={dismissed} types={{}} />
      <Facts
        ticket={ticket}
        conv={conv}
        needs={needs}
        dismiss={async (id) => {
          await dismiss(ticket.ticket, id);
          setHere((s) => new Set([...s, id]));
        }}
        timeline={{ data: { events: [{ event: "turn.started", turn: 1, vm: "v", at: "2026-12-04T10:00:00Z" }] }, loading: false }}
        tickets={tickets}
        messages={messages}
      />
    </div>
  );
}

export function mount(which: "conv" | "read", props: unknown): { unmount: () => void; rerender: (p: unknown) => void } {
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const el = (p: unknown) => (which === "conv" ? <Conv {...(p as Props)} /> : <TicketPage {...(p as Parameters<typeof TicketPage>[0])} />);
  act(() => root.render(el(props)));
  return {
    rerender: (p) => act(() => root.render(el(p))),
    unmount: () => {
      act(() => root.unmount());
      host.remove();
    },
  };
}
