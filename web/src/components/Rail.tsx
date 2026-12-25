import { createContext, useContext, type ReactNode } from "react";
import { MEANING, Moment, WatchedNow, cn } from "./ui.tsx";

/** The meanings a moment on a rail can have. */
export type RailKind = "blocked" | "fault" | "told" | "question" | "quiet";

/** The date of a time, in UTC: shown when the day changes from the row above. */
const day = (at?: string) => (at ? at.slice(0, 10) : "");

const RailNow = createContext<number>(0);

/** A rail: the line down the left, and a row for each moment, in whatever order the caller gives. */
export function Rail({
  label,
  children,
}: {
  label: string;
  children: ReactNode;
}) {
  const watched = useContext(WatchedNow);
  return (
    <RailNow.Provider value={watched ?? Date.now()}>
      <ol
        className="relative min-w-0 border-l border-line pl-4"
        aria-label={label}
      >
        {children}
      </ol>
    </RailNow.Provider>
  );
}

/**
 * One moment on the rail: the glyph in the meaning's colour, the day when it changes from the row above (`prevAt`),
 * the time first, then the words (bold and coloured when the meaning isn't quiet), and an optional detail line.
 */
export function RailRow({
  kind,
  at,
  prevAt,
  detail,
  children,
}: {
  kind: RailKind;
  at?: string;
  prevAt?: string;
  detail?: ReactNode;
  children: ReactNode;
}) {
  const now = useContext(RailNow);
  const m = MEANING[kind];
  const today = new Date(now).toISOString().slice(0, 10);
  const newDay = day(at) !== day(prevAt) && day(at) !== today;
  return (
    <li className="arrive relative min-w-0 pb-2 text-sm">
      <span
        aria-hidden
        data-meaning={kind}
        className={cn(
          "absolute -left-[1.45rem] top-0 w-4 bg-panel text-center leading-5",
          m.text,
        )}
      >
        {kind === "quiet" ? "·" : m.glyph}
      </span>
      {newDay && at && (
        <p className="mb-0.5 font-mono text-xs text-muted">{day(at)} UTC</p>
      )}
      <p className="flex min-w-0 flex-wrap items-baseline gap-x-2">
        <Moment at={at} now={now} className="font-mono text-xs text-muted" />
        <span
          className={cn(
            "min-w-0 [overflow-wrap:anywhere]",
            kind !== "quiet" && cn("font-semibold", m.text),
          )}
        >
          {kind === "blocked" && <span className="sr-only">blocked: </span>}
          {children}
        </span>
      </p>
      {detail && (
        <p className="min-w-0 text-xs text-muted [overflow-wrap:anywhere]">
          {detail}
        </p>
      )}
    </li>
  );
}
