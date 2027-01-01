// What scripts/follow.test.ts builds: the Follow control, mounted on its own.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { Follow } from "../src/components/Follow.tsx";

export { act };
export function mount(props: unknown): () => void {
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  act(() => root.render(<Follow {...(props as Parameters<typeof Follow>[0])} />));
  return () => {
    act(() => root.unmount());
    host.remove();
  };
}
