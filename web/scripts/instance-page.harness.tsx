// What scripts/instance-page.test.ts builds: the Instance page from an answer, in a DOM.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { InstanceView } from "../src/components/InstanceConfig.tsx";
import type { InstanceInfo } from "../src/instanceView.ts";

export { act };
export function mount(info: InstanceInfo, refusals: Map<string, Map<string, number>>): () => void {
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  act(() => root.render(<InstanceView info={info} refusals={refusals} />));
  return () => {
    act(() => root.unmount());
    host.remove();
  };
}
