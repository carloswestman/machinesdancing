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

import { LiveStatus } from "../src/components/LiveStatus.tsx";
import { TimeBar } from "../src/components/TimeBar.tsx";

/** The header's pill and the time bar, for scripts/timebar-dom.test.ts. */
export function mountBar(which: "pill" | "bar", props: unknown): () => void {
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  act(() => root.render(which === "pill" ? <LiveStatus {...(props as Parameters<typeof LiveStatus>[0])} /> : <TimeBar {...(props as Parameters<typeof TimeBar>[0])} />));
  return () => {
    act(() => root.unmount());
    host.remove();
  };
}
