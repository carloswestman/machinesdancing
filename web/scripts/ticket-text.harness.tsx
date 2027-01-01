// What scripts/ticket-text.test.ts builds: the Ticket section of the facts pane, mounted.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { TicketText } from "../src/components/TicketFacts.tsx";

export { act };
export function mount(text?: string): () => void {
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  act(() => root.render(<TicketText text={text} />));
  return () => {
    act(() => root.unmount());
    host.remove();
  };
}
