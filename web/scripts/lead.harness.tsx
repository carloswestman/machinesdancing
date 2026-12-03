// What scripts/lead.test.ts builds: the Lead tab's parts, and the Tickets page, in a DOM.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { LeadRunning, LeadStart } from "../src/components/Lead.tsx";
import { Chat } from "../src/components/Chat.tsx";
import { Tickets } from "../src/components/Tickets.tsx";

export { act };
export function mount(which: "start" | "running" | "tickets" | "chat", props: unknown): () => void {
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const p = props as never;
  const el = which === "start" ? <LeadStart {...(p as Parameters<typeof LeadStart>[0])} /> : which === "running" ? <LeadRunning {...(p as Parameters<typeof LeadRunning>[0])} /> : which === "chat" ? <Chat {...(p as Parameters<typeof Chat>[0])} /> : <Tickets {...(p as Parameters<typeof Tickets>[0])} />;
  act(() => root.render(el));
  return () => {
    act(() => root.unmount());
    host.remove();
  };
}
