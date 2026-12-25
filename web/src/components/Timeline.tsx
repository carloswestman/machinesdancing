import { useContext, useMemo } from "react";
import { timelineRows, type TicketEvent } from "../model.ts";
import { prLabel } from "../metrics.ts";
import { Link, WatchedNow } from "./ui.tsx";
import { Rail, RailRow } from "./Rail.tsx";

const KIND = { blocked: "blocked", fault: "fault", told: "told", plain: "quiet" } as const;

/** A ticket's state changes, turns and checks, oldest first, as a rail with a row for each. */
export function Timeline({ events, pullRequest, truncated, finished }: { events: TicketEvent[]; pullRequest?: string | null; truncated?: boolean; finished?: boolean }) {
  const watched = useContext(WatchedNow);
  const now = watched ?? Date.now();
  const rows = useMemo(() => timelineRows(events, now), [events, now]);
  return (
    <div className="panel p-3">
      {truncated && <p className="mb-2 text-xs text-muted">Only the newest events are kept: the oldest of them are not shown.</p>}
      {pullRequest && (
        <p className="mb-2 text-sm [overflow-wrap:anywhere]">
          pull request: <Link href={pullRequest}>{prLabel(pullRequest)}</Link>
        </p>
      )}
      {rows.length === 0 ? (
        <p className="text-sm text-muted">{finished ? "No events: this ticket finished before the 30 days the app keeps." : "No events yet."}</p>
      ) : (
        <Rail label="Timeline" arrive>
          {rows.map((r, i) => (
            <RailRow key={r.key} kind={KIND[r.kind]} at={r.at} prevAt={rows[i - 1]?.at} detail={r.detail}>
              {r.url ? <Link href={r.url}>{r.title}</Link> : r.title}
            </RailRow>
          ))}
        </Rail>
      )}
    </div>
  );
}
