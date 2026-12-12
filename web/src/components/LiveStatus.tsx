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
