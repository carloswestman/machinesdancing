import { health, type Source, type ToolState } from "../model.ts";
import { Badge } from "./ui.tsx";

/**
 * The page's one live indicator, in the header: "live" (a status), "not live" (a button: Go live) or
 * "replay". As wide as its longest word, so the badges' line doesn't wrap when it changes.
 */
export function LiveStatus({ replay, past, goLive }: { replay: boolean; past: boolean; goLive?: () => void }) {
  const notLive = !replay && past;
  return (
    <span className="inline-grid">
      <span className="flex [grid-area:1/1]">
        {replay ? (
          <Badge kind="active">replay</Badge>
        ) : notLive ? (
          <button type="button" aria-label="Go live" title="Go live" className="flex rounded hover:bg-line/40" onClick={goLive}>
            <Badge kind="active">not live</Badge>
          </button>
        ) : (
          <span role="status">
            <Badge kind="active">live</Badge>
          </span>
        )}
      </span>
      <span aria-hidden className="invisible flex [grid-area:1/1]">
        <Badge kind="active">not live</Badge>
      </span>
    </span>
  );
}

/**
 * The page's one health indicator: a small green dot when regisseur and mime are both up (named for
 * a screen reader), else a red pill naming what is down, with the errors as its title. As wide as
 * the widest pill, so the header doesn't move when it changes.
 */
export function Health({ tools }: { tools: Record<Source, ToolState> }) {
  const h = health(tools);
  return (
    <span className="inline-grid">
      <span className="flex items-center [grid-area:1/1]">
        {h.down.length === 0 ? (
          <span role="img" aria-label={h.text} className="ml-1 inline-block h-2.5 w-2.5 rounded-full bg-allowed" />
        ) : (
          <span title={h.title}>
            <Badge kind="refused">{h.text}</Badge>
          </span>
        )}
      </span>
      <span aria-hidden className="invisible flex [grid-area:1/1]">
        <Badge kind="refused">regisseur and mime down</Badge>
      </span>
    </span>
  );
}
