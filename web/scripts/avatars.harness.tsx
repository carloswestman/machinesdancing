// What scripts/avatars.test.ts builds: the thread, the members line and the Messages list, with avatars.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { Chat, continues } from "../src/components/Chat.tsx";
import { List, Members } from "../src/components/Messages.tsx";
import { AvatarWorldProvider } from "../src/components/Avatar.tsx";

export { act, continues };
type World = { choices?: { roles: { role: string; delivers?: string }[] }; tickets?: { ticket: string; agents?: { vm: string; role: string }[] }[] };
function into(node: React.ReactNode, w: World): () => void {
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  act(() => root.render(<AvatarWorldProvider world={w}>{node}</AvatarWorldProvider>));
  return () => {
    act(() => root.unmount());
    host.remove();
  };
}
export const mountChat = (messages: unknown[], w: World = {}, ticket?: string) => into(<Chat messages={messages as never} types={{}} ticket={ticket} />, w);
export const mountMembers = (room: unknown, w: World = {}) => into(<p><Members room={room as never} /></p>, w);
export const mountList = (items: unknown[], w: World = {}) => into(<List items={items as never} />, w);
