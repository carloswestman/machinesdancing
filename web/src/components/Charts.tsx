import type { ReactNode } from "react";
import { Bar, BarChart, CartesianGrid, ComposedChart, Legend, Line, ReferenceLine, ResponsiveContainer, Tooltip, XAxis, YAxis } from "recharts";
import { chart, colors } from "../style/tokens.ts";
import { compact, dayAxisTicks, shortDay } from "../metrics.ts";

// Nothing here moves: `isAnimationActive` is off everywhere, so the charts are
// the same whatever `prefers-reduced-motion` says, and a data refresh redraws in place.

const AXIS = { fill: colors.muted, fontSize: 12 };
const TIP = {
  contentStyle: { background: colors.raised, border: `1px solid ${colors.line}`, borderRadius: 6, color: colors.fg },
  labelStyle: { color: colors.fg },
  itemStyle: { color: colors.fg },
  cursor: { fill: "rgba(154,169,189,0.12)" },
  isAnimationActive: false,
};

export interface Series {
  key: string;
  label: string;
  color: string;
}

/** A table cell: text, or shortened text whose full form is the title. */
export type Cell = string | number | { text: string; title: string };

/** A chart with its title, what it says, and its numbers as a table: the picture is never the only way in. */
export function ChartFrame({ id, title, note, children, table }: { id: string; title: string; note?: ReactNode; children: ReactNode; table?: { head: string[]; rows: Cell[][] } }) {
  return (
    <section aria-labelledby={`${id}-h`} className="panel p-3">
      <h3 id={`${id}-h`} className="text-base font-semibold">
        {title}
      </h3>
      {note && <p className="mb-1 text-sm text-muted">{note}</p>}
      <div role="img" aria-label={`${title}: chart. The same numbers are in the table below it.`}>
        {children}
      </div>
      {table && (
        <details className="mt-2 text-sm">
          <summary className="cursor-pointer text-active">Show as a table</summary>
          <div className="mt-2 max-h-64 overflow-auto">
            <table className="w-full border-collapse text-left font-mono text-xs">
              <thead>
                <tr>
                  {table.head.map((h) => (
                    <th key={h} scope="col" className="border-b border-line px-2 py-1 font-semibold text-muted">
                      {h}
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {table.rows.map((r, i) => (
                  <tr key={i}>
                    {r.map((c, j) => (
                      <td key={j} className="border-b border-line px-2 py-1" title={typeof c === "object" ? c.title : undefined}>
                        {typeof c === "object" ? c.text : c}
                      </td>
                    ))}
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </details>
      )}
    </section>
  );
}

const MARGIN = { top: 8, right: 8, bottom: 0, left: 0 };

/** A limit on one day: a short horizontal mark at its value, nothing joining the days. Off the scale, it isn't drawn. */
function LimitMark(props: { cx?: number; cy?: number; payload?: unknown }) {
  const { cx, cy } = props;
  if (cx === undefined || cy === undefined || !Number.isFinite(cy) || cy < MARGIN.top) return null;
  return <line x1={cx - 14} x2={cx + 14} y1={cy} y2={cy} stroke={chart.budget} strokeWidth={3} strokeDasharray="5 3" />;
}

/**
 * Bars by day (stacked if there are several series). The axis follows the bars; an optional per-day limit
 * is a mark where it fits on that axis, and where it doesn't, the caption says it as a number.
 */
export function DayBars({ data, series, limit, limitLabel, height = 200, format = (n: number) => String(n) }: { data: Record<string, number | string>[]; series: Series[]; limit?: string; limitLabel?: string; height?: number; format?: (n: number) => string }) {
  const rows = data.map((d) => ({ ...d, label: d.label ?? shortDay(String(d.day)) }));
  const ticks = dayAxisTicks(rows, series.map((s) => s.key));
  return (
    <ResponsiveContainer width="100%" height={height}>
      <ComposedChart data={rows} margin={MARGIN}>
        <CartesianGrid stroke={chart.grid} vertical={false} />
        <XAxis dataKey="label" tick={AXIS} stroke={chart.grid} />
        <YAxis tick={AXIS} stroke={chart.grid} tickFormatter={(n: number) => format(n)} width={48} allowDecimals={false} domain={[0, ticks[ticks.length - 1]]} ticks={ticks} allowDataOverflow />
        <Tooltip {...TIP} formatter={(v) => (typeof v === "number" ? format(v) : String(v))} />
        <Legend wrapperStyle={{ color: colors.fg, fontSize: 12 }} />
        {series.map((s) => (
          <Bar key={s.key} dataKey={s.key} name={s.label} stackId="a" fill={s.color} isAnimationActive={false} />
        ))}
        {limit && <Line dataKey={limit} name={limitLabel ?? "budget"} stroke={chart.budget} strokeWidth={0} legendType="plainline" dot={<LimitMark />} activeDot={false} isAnimationActive={false} />}
      </ComposedChart>
    </ResponsiveContainer>
  );
}

/** Horizontal bars, one per name (tickets, reasons). */
export function NameBars({ data, series, format = (n: number) => String(n), nameKey = "name", max, width = 150, refX, stacked = true, height: fixed }: { data: Record<string, number | string | undefined>[]; series: Series[]; format?: (n: number) => string; nameKey?: string; max?: number; width?: number; refX?: number; stacked?: boolean; height?: number }) {
  const height = fixed ?? Math.min(240, Math.max(120, 32 * data.length + 60));
  return (
    <ResponsiveContainer width="100%" height={height}>
      <BarChart data={data} layout="vertical" margin={{ ...MARGIN, left: 8 }}>
        <CartesianGrid stroke={chart.grid} horizontal={false} />
        <XAxis type="number" tick={AXIS} stroke={chart.grid} tickFormatter={(n: number) => format(n)} domain={max ? [0, max] : undefined} allowDataOverflow={!!max} allowDecimals />
        <YAxis type="category" dataKey={nameKey} tick={AXIS} stroke={chart.grid} width={width} interval={0} />
        <Tooltip {...TIP} formatter={(v) => (typeof v === "number" ? format(v) : String(v))} />
        <Legend wrapperStyle={{ color: colors.fg, fontSize: 12 }} />
        {series.map((s) => (
          <Bar key={s.key} dataKey={s.key} name={s.label} stackId={stacked ? "a" : undefined} fill={s.color} isAnimationActive={false} />
        ))}
        {refX !== undefined && <ReferenceLine x={refX} stroke={chart.budget} strokeDasharray="6 4" strokeWidth={2} ifOverflow="extendDomain" label={{ value: "100% budget", position: "insideTopRight", fill: colors.fg, fontSize: 11 }} />}
      </BarChart>
    </ResponsiveContainer>
  );
}

export { compact };
