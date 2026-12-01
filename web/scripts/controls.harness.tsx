// What scripts/controls.test.ts builds: the menus mounted in a DOM.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { DayControl, SpeedMenu } from "../src/components/Controls.tsx";

export { act };
export function mount(which: "speed" | "day", props: unknown): () => void {
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  act(() => root.render(which === "speed" ? <SpeedMenu {...(props as Parameters<typeof SpeedMenu>[0])} /> : <DayControl {...(props as Parameters<typeof DayControl>[0])} />));
  return () => {
    act(() => root.unmount());
    host.remove();
  };
}
