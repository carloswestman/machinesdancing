// The egress panel: where agents connect, as a table of endpoints with a sparkline each. An agent's
// egress is its endpoints; barre's hub is everyone's, with how many agents reached each. A row opens
// to the lines behind it. The counting is endpoints.ts; this only draws it.

import { useEffect, useMemo, useState } from "react";
import { useEgress, useEgressCounts, useGraphVersion, type Live } from "../hooks.ts";
import { DEFAULT_SORT, Tally, showHosts, WINDOWS, clickSort, coversWindow, linesOf, TOP_ROWS, sortRows, sparkPoints, totals, visibleRows, windowById, type Row, type Sort, type SortKey, type WindowId } from "../endpoints.ts";
import { isBarreRefusal, type BarreLine } from "../graph.ts";
import { barreReason, barreTarget } from "../model.ts";
import { chart } from "../style/tokens.ts";
import { MEANING, Moment, Notice, Scroll, cn } from "./ui.tsx";

/** The lines of barre's, as text: nothing a VM wrote is anything but text here. */
export function EgressList({ lines, empty }: { lines: BarreLine[]; empty: string }) {
  if (lines.length === 0) return <p className="text-sm text-muted">{empty}</p>;
  return (
    <Scroll className="panel h-72">
      <ul className="divide-y divide-line/60" aria-label="Egress">
        {lines.map((l, i) => {
          const refused = isBarreRefusal(l);
          const m = refused ? MEANING.refused : MEANING.allowed;
          return (
            <li key={`${l.id ?? i}`} className="flex min-w-0 gap-2 px-1 py-1.5 text-sm">
              <span aria-hidden className={cn("w-4 shrink-0 text-center", m.text)}>
                {m.glyph}
              </span>
              <span className="min-w-0 flex-1 [overflow-wrap:anywhere]">
                <span className={cn("mr-1 font-semibold", m.text)}>{refused ? "refused" : "ok"}</span>
                <span className="font-mono">{barreTarget(l)}</span>
                {barreReason(l) ? <span className="text-muted"> · {barreReason(l)}</span> : null}
                {typeof l.pool_host === "string" ? <span className="text-muted"> · {l.pool_host}</span> : null}
              </span>
              <Moment at={typeof l.at === "string" ? l.at : undefined} className="shrink-0 font-mono text-xs text-muted" />
            </li>
          );
        })}
      </ul>
    </Scroll>
  );
}

const SW = 80;
const SH = 22;

/** Connections over the window as a line, the refused ones in the refused colour on the same line, on one scale. */
export function Sparkline({ conn, refused, label, fluid }: { conn: number[]; refused: number[]; label: string; fluid?: boolean }) {
  const max = Math.max(...conn, 1);
  // `fluid`: the width of its cell (a phone), the line's weight kept.
  const fit = fluid ? { width: "100%", preserveAspectRatio: "none" as const } : { width: SW };
  return (
    <svg role="img" aria-label={label} height={SH} viewBox={`0 0 ${SW} ${SH}`} className="block" {...fit}>
      <polyline points={sparkPoints(conn, max, SW, SH)} fill="none" stroke={chart.agent} strokeWidth={1.5} strokeLinejoin="round" vectorEffect="non-scaling-stroke" />
      {refused.some((v) => v > 0) && <polyline points={sparkPoints(refused, max, SW, SH)} fill="none" stroke={chart.refused} strokeWidth={1.5} strokeLinejoin="round" vectorEffect="non-scaling-stroke" />}
    </svg>
  );
}

const HEADS: { key: SortKey | null; label: string; right?: boolean }[] = [
  { key: "name", label: "Endpoint" },
  { key: null, label: "Trend" },
  { key: "volume", label: "Connections", right: true },
  { key: "refused", label: "Refused", right: true },
  { key: "last", label: "Last seen", right: true },
];

/** The table of endpoints of the lines or counts given; `hub` adds the agents column. */
export function EndpointTable({ rows, lines, now, hub, empty }: { rows: Row[]; lines: BarreLine[]; now: number; hub: boolean; empty: string }) {
  const [sort, setSort] = useState<Sort>(DEFAULT_SORT);
  const [open, setOpen] = useState<string | null>(null);
  const [expanded, setExpanded] = useState(false);
  const sorted = useMemo(() => sortRows(rows, sort), [rows, sort]);
  const shown = visibleRows(sorted, expanded);
  if (rows.length === 0) return <p className="text-sm text-muted">{empty}</p>;
  const heads = HEADS;
  const withHosts = showHosts(rows);
  const cols = heads.length + (hub ? 1 : 0) + (withHosts ? 1 : 0);
  return (
    <div className="panel overflow-x-auto">
      <table className="w-full text-sm" aria-label="Endpoints">
        <thead>
          <tr className="border-b border-line text-left text-xs text-muted">
            {heads.map((h) => (
              <th key={h.label} scope="col" className={cn("px-0.5 py-1.5 font-medium align-bottom", h.right && "text-right", h.label === "Trend" && "hidden sm:table-cell")} aria-sort={h.key && h.key === sort.key ? (sort.desc ? "descending" : "ascending") : undefined}>
                {h.key ? (
                  <button type="button" className="hover:text-fg" onClick={() => setSort(clickSort(sort, h.key!))}>
                    {h.label}
                    {h.key === sort.key && <span aria-hidden> {sort.desc ? "↓" : "↑"}</span>}
                  </button>
                ) : h.label === "Trend" ? (
                  <span className="sr-only">{h.label}</span>
                ) : (
                  h.label
                )}
              </th>
            ))}
            {withHosts && (
              <th scope="col" className="px-0.5 py-1.5 text-left font-medium">
                Host
              </th>
            )}
            {hub && (
              <th scope="col" className="px-0.5 py-1.5 text-right font-medium">
                Agents
              </th>
            )}
          </tr>
        </thead>
        <tbody className="divide-y divide-line/60">
          {shown.map((r) => {
            const isOpen = open === r.key;
            const label = `${r.connections} connections${r.refusals ? `, ${r.refusals} refused` : ""} over the window`;
            return (
              <FragmentRows key={r.key}>
                <tr className="align-top">
                  <td className="min-w-[4rem] max-w-[18rem] px-0.5 py-1.5 [overflow-wrap:normal]">
                    <button type="button" aria-expanded={isOpen} aria-label={`${r.key}: ${isOpen ? "close" : "open"} its lines`} className="text-left" onClick={() => setOpen(isOpen ? null : r.key)}>
                      <span aria-hidden className="text-muted">
                        {isOpen ? "▾ " : "▸ "}
                      </span>
                      <span className="font-mono" title={r.key}>
                        {breakable(r.key)}
                      </span>
                      {r.ports.length > 0 && <span className="whitespace-nowrap font-mono text-muted">{r.ports.map((p) => `:${p}`).join("")}</span>}
                    </button>
                    {r.isNew && <span className="ml-2 rounded border border-line px-1 text-xs text-muted">new</span>}
                    {r.refusals > 0 && (
                      <span className={cn("block text-xs", MEANING.refused.text)}>
                        <span aria-hidden>✕ </span>refused{r.reason ? <span className="text-muted"> · {r.reason}</span> : null}
                      </span>
                    )}
                    <div className="mt-1 sm:hidden">
                      <Sparkline conn={r.conn} refused={r.refused} label={label} fluid />
                    </div>
                  </td>
                  <td className="hidden px-0.5 py-1.5 sm:table-cell">
                    <Sparkline conn={r.conn} refused={r.refused} label={label} />
                  </td>
                  <td className="px-0.5 py-1.5 text-right font-mono">{r.connections}</td>
                  <td className={cn("px-0.5 py-1.5 text-right font-mono", r.refusals > 0 && MEANING.refused.text)}>{r.refusals}</td>
                  <td className="whitespace-nowrap px-1 py-1.5 text-right text-xs text-muted"><Moment at={r.last} now={now} /></td>
                  {withHosts && <td className="px-0.5 py-1.5 font-mono text-xs">{r.hosts.join(", ")}</td>}
                  {hub && <td className="px-0.5 py-1.5 text-right font-mono">{r.agents.length}</td>}
                </tr>
                {isOpen && (
                  <tr>
                    <td colSpan={cols} className="space-y-2 bg-void/40 px-3 py-2">
                      {hub && <p className="text-sm text-muted">Agents: <span className="font-mono">{r.agents.join(", ")}</span></p>}
                      <EgressList lines={linesOf(lines, r.key)} empty="The lines of this endpoint aren't in what this page has." />
                    </td>
                  </tr>
                )}
              </FragmentRows>
            );
          })}
        </tbody>
      </table>
      {rows.length > TOP_ROWS && (
        <button type="button" className="w-full px-1 py-1.5 text-left text-sm underline" aria-expanded={expanded} onClick={() => setExpanded(!expanded)}>
          {expanded ? `Show top ${TOP_ROWS}` : `Show all ${rows.length} endpoints`}
        </button>
      )}
    </div>
  );
}

/** A name that may break after a dot and nowhere else, so its labels read whole. */
function breakable(key: string): React.ReactNode {
  return key.split(".").map((part, i) => (i === 0 ? part : [<wbr key={i} />, `.${part}`]));
}

function FragmentRows({ children }: { children: React.ReactNode }) {
  return <>{children}</>;
}

/** The egress of one VM (`vm`), or of all of them (the hub): the window, and the endpoints in it. */
export function EgressTable({ vm, live }: { vm?: string; live: Live }) {
  useGraphVersion(live.graph);
  const [win, setWin] = useState<WindowId>("24h");
  const [wall, setWall] = useState(() => Date.now());
  useEffect(() => {
    const t = setInterval(() => setWall(Date.now()), 15_000);
    return () => clearInterval(t);
  }, []);
  const w = windowById(win);
  const replay = live.replay !== undefined;
  // Watching a moment of the past: the window ends there. A replay from the address has only its own lines.
  const travelling = live.past && !replay;
  const at = live.past && live.time ? live.time.state.at : wall;
  const to = (Math.floor(at / w.bucket) + 1) * w.bucket;
  const from = to - w.ms;
  const recent = useEgress(vm, live.ticks.mime, !live.past);
  const fetchedLines = recent.data?.lines;
  const needCounts = travelling || (fetchedLines !== undefined && !coversWindow(fetchedLines, from));
  const counts = useEgressCounts(vm, from, to, w.bucket, needCounts);
  const g = live.graph;
  const lines = useMemo(() => {
    const byId = new Map<string, BarreLine>();
    for (const l of [...(fetchedLines ?? []), ...(vm ? g.egressOf(vm) : g.egressAll())]) byId.set(String(l.id ?? `${l.at}-${l.name}-${byId.size}`), l);
    return [...byId.values()];
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [fetchedLines, vm, g.version]);
  const rows = useMemo(() => {
    const t = new Tally(from, to, w.bucket);
    if (needCounts) {
      if (counts.data) {
        t.addCounts(counts.data);
        // What the record's counts don't have: the lines the stream brought after them.
        if (!travelling) t.addAll(lines.filter((l) => counts.data!.through == null || String(l.id ?? "") > counts.data!.through));
      }
    } else {
      t.addAll(lines);
    }
    return t.rows();
  }, [needCounts, counts.data, lines, from, to, w.bucket, travelling]);
  const waiting = needCounts ? counts.data === undefined && !counts.error : !live.past && recent.data === undefined && !recent.error;
  const error = needCounts ? counts.error : recent.error;
  return (
    <div className="space-y-2">
      <div role="group" aria-label="Window" className="flex flex-wrap gap-1">
        {WINDOWS.map((x) => (
          <button
            key={x.id}
            type="button"
            aria-pressed={x.id === win}
            className={cn("rounded border px-2 py-0.5 text-sm", x.id === win ? "border-active text-active" : "border-line text-muted hover:text-fg")}
            onClick={() => setWin(x.id)}
          >
            {x.label}
          </button>
        ))}
      </div>
      {!waiting && (() => {
        const t = totals(rows);
        return (
          <p className="text-sm">
            <span className="font-mono">{t.connections}</span> connections · <span className={cn("font-mono", t.refused > 0 && MEANING.refused.text)}>{t.refused}</span> <span className={cn(t.refused > 0 && MEANING.refused.text)}>refused</span>
          </p>
        );
      })()}
      {error && <Notice kind="refused" title={`barre: ${error.message}`}>Showing what this page has seen.</Notice>}
      {counts.data?.truncated && needCounts && <p className="text-xs text-muted">The window is longer than what was read: the oldest part is missing.</p>}
      {waiting ? <p className="text-sm text-muted">Loading…</p> : <EndpointTable rows={rows} lines={lines} now={at} hub={vm === undefined} empty={vm ? "barre has logged nothing for this VM in the window." : "barre has logged nothing in the window."} />}
    </div>
  );
}
