import { memo } from "react";
import { STATE_WORD, edgeParts, type AgentState, type Hub, type Selection } from "../graph.ts";
import { CANT_WAKE } from "../model.ts";
import { MEANING, cn } from "./ui.tsx";

export interface RowData {
  /** The tag of a lead (its role's name): a role that delivers messages. */
  lead?: string;
  ticket: string;
  vm: string;
  id: string;
  state: AgentState;
  waited?: string;
  reason?: string;
  checked: boolean;
  /** Set while its wake keeps failing: the error. */
  wakeFailing?: string;
  /** Set while its VM is parked: "12m", how long, and why. Beside its state. */
  parked?: { since?: string; reason?: string };
  edges: { id: string; vm: string; hub: Hub; passed: number; refused: number; marked: boolean }[];
  /** "node", or the id of the selected edge of this row. */
  selected?: string;
}

/** A row of the list: made of plain values, so it is drawn again only when what it says changed. */
export const AgentRow = memo(
  function AgentRow({ row, onSelect }: { row: RowData; onSelect: (s: Selection) => void }) {
    const w = STATE_WORD[row.state];
    const m = row.state === "question" || row.state === "review" ? MEANING.question : row.state === "blocked" ? MEANING.blocked : row.state === "turn" ? MEANING.active : MEANING.quiet;
    return (
      <li className="min-w-0 space-y-1 px-3 py-2 text-sm">
        <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1">
          <button type="button" className="min-w-0 break-all text-left font-mono font-semibold text-active underline underline-offset-2" aria-pressed={row.selected === "node"} onClick={() => onSelect({ node: row.id, ticket: row.ticket })}>
            {row.ticket || row.vm}
          </button>
          <span className={cn("font-semibold", m.text)}>
            <span aria-hidden>{row.parked && row.state === "waiting" ? "◌" : w.glyph} </span>
            {row.parked && row.state === "waiting" ? "" : w.word}
            {row.waited ? `, ${row.waited}` : ""}
            {row.parked ? `${row.state === "waiting" ? "parked" : " · parked"}${row.parked.since ? ` ${row.parked.since}` : ""}${row.parked.reason ? ` · ${row.parked.reason}` : ""}` : ""}
            {row.wakeFailing !== undefined ? ` · ${CANT_WAKE}` : ""}
          </span>
          {row.checked && (
            <span className="font-semibold text-refused">
              <span aria-hidden>✕ </span>refused: check failed
            </span>
          )}
          {row.lead && <span className="chip">{row.lead}</span>}
          <span className="font-mono text-xs text-muted">{row.vm}</span>
        </div>
        {row.wakeFailing && <p className="text-xs text-muted [overflow-wrap:anywhere]">{row.wakeFailing}</p>}
        {row.state === "blocked" && row.reason && <p className="text-xs text-muted [overflow-wrap:anywhere]">{row.reason}</p>}
        {row.edges.length > 0 && (
          <div className="flex flex-wrap gap-2 text-xs">
            {row.edges.map((e) => (
              <button key={e.id} type="button" className="chip" aria-pressed={row.selected === e.id} onClick={() => onSelect({ edge: e.id, vm: e.vm, hub: e.hub, ticket: row.ticket })}>
                {e.hub === "barre" ? "egress" : `with ${e.hub}`} {edgeParts(e.passed, e.refused, e.marked).passed}
                {e.marked && e.refused > 0 && <span className="text-refused">{edgeParts(e.passed, e.refused, true).refused}</span>}
              </button>
            ))}
          </div>
        )}
      </li>
    );
  },
  (a, b) => a.onSelect === b.onSelect && JSON.stringify(a.row) === JSON.stringify(b.row),
);
