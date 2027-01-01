import { useContext, useMemo } from "react";
import { timelineRows, type TicketEvent } from "../model.ts";
import { prLabel } from "../metrics.ts";
import { Link, Scroll, WatchedNow } from "./ui.tsx";
import { Rail } from "./Rail.tsx";
import { EventRow } from "./EventLine.tsx";

/** A ticket's state changes, turns and checks, newest first, as a rail with a row for each. */
export function Timeline({ events, pullRequest, truncated, finished }: { events: TicketEvent[]; pullRequest?: string | null; truncated?: boolean; finished?: boolean }) {
  const watched = useContext(WatchedNow);
  const now = watched ?? Date.now();
  const rows = useMemo(() => timelineRows(events, now).reverse(), [events, now]);
  return (
    <section aria-labelledby="timeline-h" className="panel space-y-2 p-3">
      <h3 id="timeline-h" className="text-lg font-semibold">
        Timeline
      </h3>
      {truncated && <p className="mb-2 text-xs text-muted">Only the newest events are kept: the oldest of them are not shown.</p>}
      {pullRequest && (
        <p className="mb-2 text-sm [overflow-wrap:anywhere]">
          pull request: <Link href={pullRequest}>{prLabel(pullRequest)}</Link>
        </p>
      )}
      {rows.length === 0 ? (
        <p className="text-sm text-muted">{finished ? "No events: this ticket finished before the 30 days the app keeps." : "No events yet."}</p>
      ) : (
        <Scroll max="max-h-[55vh] xl:max-h-[calc(100vh-22rem)]">
          <Rail label="Timeline" arrive>
            {rows.map((r, i) => (
              <EventRow key={r.key} row={r} prevAt={rows[i - 1]?.at} />
            ))}
          </Rail>
        </Scroll>
      )}
    </section>
  );
}
