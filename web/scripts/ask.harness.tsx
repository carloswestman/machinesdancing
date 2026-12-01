// What scripts/ask.test.ts builds: the Ask box and the Conversation mounted in a DOM.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { AskUnder } from "../src/components/Actions.tsx";
import { Chat } from "../src/components/Chat.tsx";
import { ApiError } from "../src/model.ts";

export { act, ApiError };
export function mount(which: "ask" | "chat", props: unknown): () => void {
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  act(() => root.render(which === "ask" ? <AskUnder {...(props as Parameters<typeof AskUnder>[0])} /> : <Chat {...(props as Parameters<typeof Chat>[0])} />));
  return () => {
    act(() => root.unmount());
    host.remove();
  };
}
