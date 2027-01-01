// What scripts/schedules.test.ts builds: the board's Recurring section, a schedule's page and the schedule form in a DOM.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { Tickets } from "../src/components/Tickets.tsx";
import { SchedulePage } from "../src/components/SchedulePage.tsx";
import { TicketForm } from "../src/components/NewTicket.tsx";

export { act };
export function mount(which: "board" | "page" | "form", props: unknown): () => void {
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const el = which === "board" ? <Tickets {...(props as Parameters<typeof Tickets>[0])} /> : which === "page" ? <SchedulePage {...(props as Parameters<typeof SchedulePage>[0])} /> : <TicketForm {...(props as Parameters<typeof TicketForm>[0])} />;
  act(() => root.render(el));
  return () => {
    act(() => root.unmount());
    host.remove();
  };
}
