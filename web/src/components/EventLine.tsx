import type { TimelineRow } from "../model.ts";
import { Link } from "./ui.tsx";
import { RailRow } from "./Rail.tsx";

const KIND = { blocked: "blocked", fault: "fault", told: "told", plain: "quiet" } as const;

/** One event of a ticket as a row of a rail: the one place its words and look come from, for the Timeline and for the conversation's thread. */
export function EventRow({ row, prevAt }: { row: TimelineRow; prevAt?: string }) {
  return (
    <RailRow kind={KIND[row.kind]} at={row.at} prevAt={prevAt} detail={row.detail}>
      {row.url ? <Link href={row.url}>{row.title}</Link> : row.title}
    </RailRow>
  );
}
