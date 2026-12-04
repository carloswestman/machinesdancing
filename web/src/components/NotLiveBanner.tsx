import { stamp } from "../timebar.ts";
import { NOT_LIVE_WRAPPER } from "./notLiveBanner.ts";

/**
 * The "Not live" notice. It floats over the page's bottom edge (out of the flow) so it takes no room:
 * it can appear and go without moving anything, and leaves no gap behind when it goes.
 */
export function NotLiveBanner({ at, playing, speed, goLive }: { at: number; playing: boolean; speed: number; goLive: () => void }) {
  return (
    <div className={NOT_LIVE_WRAPPER}>
      <p data-banner="not-live" className="pointer-events-auto rounded border border-line bg-raised px-3 py-2 text-muted shadow-lg" aria-live="off">
        <strong className="text-fg">Not live</strong>: the graph is at {stamp(at)}
        {playing ? `, playing at ${speed}×` : ", paused"}.
        <span className="hidden sm:inline"> The graph, its list, its panel and the feed on the graph page show that moment; the Tickets page, Now, Finished and the dashboard are the instance as it is now.</span>{" "}
        <button type="button" className="btn !py-0.5" onClick={goLive}>
          Go live
        </button>
      </p>
    </div>
  );
}
