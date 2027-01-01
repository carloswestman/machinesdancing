// What scripts/role-colors.test.ts builds: the thread, the members line and the chips, under the role colours.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { Chat } from "../src/components/Chat.tsx";
import { List, Members } from "../src/components/Messages.tsx";
import { InstanceView } from "../src/components/InstanceConfig.tsx";
import { RoleColorsProvider, RoleName } from "../src/roleColor.tsx";

export { act };
type Props = { choices?: { roles: { role: string; color?: string | null }[] }; tint?: number };
function into(node: React.ReactNode, p: Props): () => void {
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  act(() => root.render(<RoleColorsProvider choices={p.choices} tint={p.tint}>{node}</RoleColorsProvider>));
  return () => {
    act(() => root.unmount());
    host.remove();
  };
}
export const mountChat = (messages: unknown[], p: Props = {}) => into(<Chat messages={messages as never} types={{}} />, p);
export const mountMembers = (room: unknown, p: Props = {}) => into(<p><Members room={room as never} /></p>, p);
export const mountList = (items: unknown[], p: Props = {}) => into(<List items={items as never} />, p);
export const mountChip = (role: string, p: Props = {}) => into(<RoleName role={role} className="chip" />, p);
export const mountInstance = (info: unknown, p: Props = {}) => into(<InstanceView info={info as never} refusals={new Map()} />, p);
