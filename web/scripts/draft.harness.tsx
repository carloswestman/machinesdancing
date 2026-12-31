// What scripts/draft.test.ts builds: the draft's reading view, the form and the draft card in a DOM.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { TicketActions } from "../src/components/TicketFacts.tsx";
import { TicketForm } from "../src/components/NewTicket.tsx";
import { DraftCard } from "../src/components/Tickets.tsx";

export { act };
export function mount(which: "view" | "form" | "card", props: unknown): () => void {
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const el = which === "view" ? <TicketActions {...(props as Parameters<typeof TicketActions>[0])} /> : which === "form" ? <TicketForm {...(props as Parameters<typeof TicketForm>[0])} /> : <DraftCard {...(props as Parameters<typeof DraftCard>[0])} />;
  act(() => root.render(el));
  return () => {
    act(() => root.unmount());
    host.remove();
  };
}
