// What scripts/keep.test.ts builds: each box of unsent text, mounted and unmounted like a tab switch.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { AskUnder } from "../src/components/Actions.tsx";
import { Feed } from "../src/components/Feed.tsx";
import { Chat } from "../src/components/Chat.tsx";
import { LeadRunning } from "../src/components/Lead.tsx";
import { TicketForm, keptFields } from "../src/components/NewTicket.tsx";

export { act, keptFields };
type P<T> = Parameters<T extends (p: infer A) => unknown ? (p: A) => unknown : never>[0];
export function mount(which: "ask" | "chat" | "lead" | "form" | "feed", props: unknown): () => void {
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const el =
    which === "ask" ? <AskUnder {...(props as P<typeof AskUnder>)} /> : which === "chat" ? <Chat {...(props as P<typeof Chat>)} /> : which === "feed" ? <Feed {...(props as P<typeof Feed>)} /> : which === "lead" ? <LeadRunning {...(props as P<typeof LeadRunning>)} /> : <TicketForm {...(props as P<typeof TicketForm>)} />;
  act(() => root.render(el));
  return () => {
    act(() => root.unmount());
    host.remove();
  };
}
