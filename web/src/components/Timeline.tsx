import { useMemo } from "react";
import { timelineRow, type TicketEvent } from "../model.ts";
import { MEANING, Link, cn, time } from "./ui.tsx";

const KIND = { blocked: "blocked", fault: "fault", told: "told", plain: "quiet" } as const;

/** The date of a time, in UTC: shown when the day changes from the row above. */
const day = (at?: string) => (at ? at.slice(0, 10) : "");

/** A ticket's state changes, turns and checks, oldest first, as a rail with a row for each. */
export function Timeline({ events, pullRequest, truncated }: { events: TicketEvent[]; pullRequest?: string | null; truncated?: boolean }) {
  const rows = useMemo(() => events.map((e, i) => timelineRow(e, i)), [events]);
  return (
    <div className="panel p-3">
      {truncated && <p className="mb-2 text-xs text-muted">Only the newest events are kept: the oldest of them are not shown.</p>}
      {pullRequest && (
        <p className="mb-2 text-sm [overflow-wrap:anywhere]">
          pull request: <Link href={pullRequest} />
        </p>
      )}
      {rows.length === 0 ? (
        <p className="text-sm text-muted">No events yet.</p>
      ) : (
        <ol className="relative min-w-0 border-l border-line pl-4" aria-label="Timeline">
          {rows.map((r, i) => {
            const m = MEANING[KIND[r.kind]];
            const newDay = day(r.at) !== day(rows[i - 1]?.at);
            return (
              <li key={r.key} className="arrive relative min-w-0 pb-2 text-sm">
                <span aria-hidden className={cn("absolute -left-[1.45rem] top-0 w-4 bg-panel text-center leading-5", m.text)}>
                  {r.kind === "plain" ? "·" : m.glyph}
                </span>
                {newDay && r.at && <p className="mb-0.5 font-mono text-xs text-muted">{day(r.at)} UTC</p>}
                <p className="flex min-w-0 flex-wrap items-baseline gap-x-2">
                  <span className="font-mono text-xs text-muted">{time(r.at)}</span>
                  <span className={cn("min-w-0 [overflow-wrap:anywhere]", r.kind !== "plain" && cn("font-semibold", m.text))}>
                    {r.kind === "blocked" && <span className="sr-only">blocked: </span>}
                    {r.title}
                  </span>
                  {r.url && <Link href={r.url}>link</Link>}
                </p>
                {r.detail && <p className="min-w-0 text-xs text-muted [overflow-wrap:anywhere]">{r.detail}</p>}
              </li>
            );
          })}
        </ol>
      )}
    </div>
  );
}
