import { useState, type ReactNode } from "react";
import type { Loaded } from "../hooks.ts";
import { useMetrics } from "../hooks.ts";
import { oneLine } from "../text.ts";
import {
  DEFAULT_RANGE,
  RANGES,
  closeToBudget,
  compact,
  problemDays,
  problemTotal,
  timeShares,
  duration,
  gaps,
  unavailable,
  nowSummary,
  hostLines,
  hostText,
  NOW_GRID,
  ready,
  type Metrics,
  type Range,
} from "../metrics.ts";
import { slotCount, type TicketList } from "../model.ts";
import { chart } from "../style/tokens.ts";
import { go, pageHref } from "../route.ts";
import { Badge, Notice, cn } from "./ui.tsx";
import { ChartFrame, DayBars, NameBars, type Cell } from "./Charts.tsx";

function TicketLink({ id }: { id: string }) {
  return (
    <a
      href={pageHref(`/messages/${encodeURIComponent(id)}`)}
      onClick={(e) => {
        if (e.metaKey || e.ctrlKey || e.shiftKey || e.button !== 0) return;
        e.preventDefault();
        go(`/messages/${encodeURIComponent(id)}`);
      }}
      className="font-mono text-sm"
    >
      {id}
    </a>
  );
}

function Card({ title, value, href, children, glow }: { title: string; value: ReactNode; href: string; children?: ReactNode; glow?: string }) {
  return (
    <a
      href={href}
      onClick={(e) => {
        if (e.metaKey || e.ctrlKey || e.shiftKey || e.button !== 0) return;
        e.preventDefault();
        go(href);
      }}
      className={cn("panel block min-w-0 break-words p-3 text-inherit no-underline", glow && "glow")}
      style={glow ? { ["--glow" as string]: glow } : undefined}
    >
      <p className="text-sm text-muted">{title}</p>
      <p className="text-2xl font-semibold text-fg">{value}</p>
      {children && <div className="mt-1 space-y-0.5 text-sm">{children}</div>}
    </a>
  );
}

/** The live part: agents and slots, the queue, tickets in review, blocked tickets with their reasons. */
export function Now({ list }: { list?: TicketList }) {
  const n = nowSummary(list);
  const all = slotCount(n.slots);
  const hosts = hostLines(n.slots);
  return (
    <section aria-labelledby="now-h" className="space-y-3">
      <h2 id="now-h" className="text-lg font-semibold">
        Now
      </h2>
      {!list && <p className="text-muted">Loading…</p>}
      {list && (
        <div className={NOW_GRID}>
          <Card title="Agents" value={n.agents} href={pageHref("/")}>
            {n.parked > 0 && <p className="text-muted">{n.parked} parked</p>}
            <p className="text-muted">{n.inTurn} in a turn</p>
            {all && (
              <p className="text-muted">
                Slots {all.used} of {all.total}
              </p>
            )}
            {hosts.map((h) => (
              <p key={h.name} className={h.reachable ? "text-muted" : "text-fg"}>
                {!h.reachable && <span aria-hidden>✕ </span>}
                {hostText(h)}
              </p>
            ))}
            {n.slots && (
              <p className="text-muted">
                this instance may run {n.slots.max ?? "any number"}
              </p>
            )}
          </Card>
          <Card title="Queue" value={n.queue.length} href={pageHref("/tickets")}>
            {n.queue.slice(0, 5).map((q) => (
              <p key={q} className="font-mono text-xs text-muted">
                {q}
              </p>
            ))}
            {n.queue.length > 5 && <p className="text-xs text-muted">and {n.queue.length - 5} more</p>}
          </Card>
          <Card title="In review" value={n.review.length} href={pageHref("/tickets")}>
            {n.review.length > 0 && <p className="text-muted">waiting for you</p>}
            {n.review.map((t) => (
              <p key={t.ticket} className="font-mono text-xs text-muted">
                {t.ticket}
              </p>
            ))}
          </Card>
          <Card title="Blocked" value={n.blocked.length} href={pageHref("/tickets")} glow={n.blocked.length ? "var(--c-blocked)" : undefined}>
            {n.blocked.map((b) => (
              <p key={b.ticket}>
                <Badge kind="blocked" /> <span className="font-mono text-xs">{b.ticket}</span> <span className="text-muted">{b.reason}</span>
              </p>
            ))}
          </Card>
        </div>
      )}
    </section>
  );
}

function Tile({ label, value, hint }: { label: string; value: ReactNode; hint?: string }) {
  return (
    <div className="panel p-3">
      <p className="text-sm text-muted">{label}</p>
      <p className="text-xl font-semibold">{value}</p>
      {hint && <p className="text-sm text-muted">{hint}</p>}
    </div>
  );
}

/** What a section lacks: the tool it needs is down, or was never read. */
function Missing({ titles, tools, m }: { titles: string[]; tools: string[]; m: Metrics }) {
  const why = tools.map((t) => `${t}${m.sources[t as "regisseur" | "mime"]?.error ? ` (${m.sources[t as "regisseur" | "mime"].error})` : ""}`).join(", ");
  return (
    <Notice kind="refused" title={`${titles.join(", ")}: not available`}>
      {why} can't be read yet, so {titles.length === 1 ? "this needs" : "these need"} {tools.length === 1 ? "it" : "them"}. What doesn't depend on {tools.length === 1 ? "it" : "them"} is below.
    </Notice>
  );
}

function RangePicker({ range, onChange }: { range: Range; onChange: (r: Range) => void }) {
  return (
    <div role="group" aria-label="Range" className="flex gap-1">
      {RANGES.map((r) => (
        <button key={r} type="button" aria-pressed={r === range} onClick={() => onChange(r)} className={cn("btn", r === range && "border-active text-active")}>
          {r === "1d" ? "Today" : r === "7d" ? "7 days" : "30 days"}
        </button>
      ))}
    </div>
  );
}

/** Tokens per day: input, output and cache written add up to the Tokens tile; cache reads are apart, off until asked for. */
function TokensDay({ m }: { m: Metrics }) {
  const [reads, setReads] = useState(false);
  const days = m.usage.per_day ?? [];
  return (
    <ChartFrame
      id="tokens-day"
      title="Tokens per day"
      table={{ head: ["day", "tokens", "in", "out", "cache write", "cache read"], rows: days.map((d) => [d.day, d.tokens, d.tokens_in, d.tokens_out, d.tokens_cache_write, d.tokens_cache_read]) }}
    >
      <DayBars
        data={days as never}
        format={compact}
        series={[
          { key: "tokens_in", label: "input", color: chart.tokensIn },
          { key: "tokens_out", label: "output", color: chart.tokensOut },
          { key: "tokens_cache_write", label: "cache written", color: chart.cacheWrite },
        ]}
      />
      <label className="mt-2 flex items-center gap-2 text-sm">
        <input type="checkbox" checked={reads} onChange={(e) => setReads(e.target.checked)} />
        Show cache reads apart ({compact(m.usage.totals?.tokens_cache_read)} in the range)
      </label>
      {reads && (
        <div className="mt-2">
          <DayBars data={days as never} format={compact} height={140} series={[{ key: "tokens_cache_read", label: "cache read (not in Tokens)", color: chart.cacheRead }]} />
        </div>
      )}
    </ChartFrame>
  );
}

/** Where the time goes: one stacked bar for the range, in per cent. */
function TimeGoes({ m }: { m: Metrics }) {
  const sh = timeShares(m.cycle.tickets);
  return (
    <ChartFrame
      id="cycle"
      title="Where the time goes"
      table={{ head: ["ticket", "cycle", "agent", "human", "other", "start"], rows: (m.cycle.tickets ?? []).map((r) => [r.ticket, duration(r.cycle_s), duration(r.agent_s), duration(r.human_s), duration(r.other_s), r.start_basis]) }}
    >
      {sh ? (
        <NameBars
          data={[{ name: "cycle time", agent: sh.agent, human: sh.human, other: sh.other }]}
          format={(n) => `${n}%`}
          max={100}
          height={150}
          width={80}
          series={[
            { key: "agent", label: `agent turns ${sh.agent}%`, color: chart.agent },
            { key: "human", label: `waiting for you ${sh.human}%`, color: chart.human },
            { key: "other", label: `queue, blocked ${sh.other}%`, color: chart.other },
          ]}
        />
      ) : (
        <p className="py-4 text-muted">No finished ticket with a known start in this range.</p>
      )}
    </ChartFrame>
  );
}

const PROBLEM_LABEL: Record<string, string> = { block: "block", "failed-ready": "failed ready-for-review", "mime-refused": "mime refused", "barre-refused": "barre refused" };
const KIND_LABEL = { blocks: "blocks", failed: "failed ready-for-review", mime: "messages mime refused", barre: "connections barre refused" } as const;

/** What went wrong: four kinds of problem per day, or one line when there were none. */
function Problems({ m }: { m: Metrics }) {
  const rows = problemDays(m);
  const none = problemTotal(rows) === 0;
  const barre = m.refusals.barre;
  const table = {
    head: ["problem", "reason", "ticket", "count", "day"],
    rows: [
      ...[...(m.problems.list ?? [])].sort((a, b) => String(b.day).localeCompare(String(a.day))).map((p): Cell[] => [PROBLEM_LABEL[p.kind] ?? p.kind, { text: oneLine(p.reason), title: p.reason }, p.ticket ?? "not recorded", 1, p.day]),
    ],
  };
  return (
    <ChartFrame id="problems" title="Problems per day" table={table}>
      {none ? (
        <p className="py-4 text-muted">No problems in this range.</p>
      ) : (
        <DayBars
          data={rows as never}
          series={[
            { key: "blocks", label: KIND_LABEL.blocks, color: chart.blocked },
            { key: "failed", label: KIND_LABEL.failed, color: chart.check },
            { key: "mime", label: KIND_LABEL.mime, color: chart.refused },
            { key: "barre", label: KIND_LABEL.barre, color: chart.nudge },
          ]}
        />
      )}
      {barre.available === false && <p className="mt-1 text-sm text-muted">{`barre: can't be read${barre.error ? ` (${barre.error})` : ""}`}</p>}
    </ChartFrame>
  );
}

/** Tickets that used half or more of a budget, only when there are some. */
function CloseToBudget({ m }: { m: Metrics }) {
  const rows = closeToBudget(m.usage.per_ticket);
  if (rows.length === 0) return null;
  return (
    <section aria-labelledby="close-h" className="panel p-3">
      <h3 id="close-h" className="text-base font-semibold">
        Close to its budget
      </h3>
      <ul className="mt-1 space-y-0.5 text-sm">
        {rows.map((r) => (
          <li key={r.ticket}>
            <TicketLink id={r.ticket} /> <span className="font-semibold">{`${r.percent}%`}</span> <span className="text-muted">{`of its ${r.budget} budget`}</span>
          </li>
        ))}
      </ul>
    </section>
  );
}

/** The tiles and charts over the range, from /api/metrics. */
export function Charts({ m }: { m: Metrics }) {
  const sh = timeShares(m.cycle.tickets);
  const totals = m.usage.totals;
  const done = ready(m.throughput) ? m.throughput.total : undefined;
  return (
    <div className="space-y-4">
      {(["regisseur", "mime"] as const).map((t) =>
        m.sources[t].loaded && !m.sources[t].available ? (
          <Notice key={t} kind="blocked" title={`${t} is down`}>
            Showing what was last read from it{m.sources[t].error ? ` (${m.sources[t].error})` : ""}. The page retries.
          </Notice>
        ) : null,
      )}
      {unavailable(m).map((u) => (
        <Missing key={u.tools.join()} titles={u.titles} tools={u.tools} m={m} />
      ))}

      <div className="grid grid-cols-3 gap-3">
        <Tile label="Tickets done" value={done ?? "unknown"} />
        <Tile label="Median cycle time" value={ready(m.cycle) ? duration(m.cycle.median_cycle_s) : "unknown"} hint={sh ? `${sh.human}% waiting for you` : undefined} />
        <Tile label="Tokens" value={ready(m.usage) ? compact(totals?.tokens) : "unknown"} hint={ready(m.usage) && totals && done ? `≈ ${compact(Math.round(totals.tokens / done))} per ticket` : undefined} />
      </div>

      {gaps(m).length > 0 && (
        <details className="panel p-3 text-sm">
          <summary className="cursor-pointer font-semibold">What these numbers can't say ({gaps(m).length})</summary>
          <ul className="mt-2 list-disc space-y-1 pl-5 text-muted">
            {gaps(m).map((g) => (
              <li key={g}>{g}</li>
            ))}
          </ul>
        </details>
      )}

      <div className="grid items-stretch gap-3 lg:grid-cols-2">
        {ready(m.throughput) && (
          <ChartFrame id="throughput" title="Tickets done per day" table={{ head: ["day", "done"], rows: (m.throughput.per_day ?? []).map((d) => [d.day, d.done]) }}>
            <DayBars data={m.throughput.per_day ?? []} series={[{ key: "done", label: "tickets done", color: chart.done }]} />
          </ChartFrame>
        )}
        {ready(m.cycle) && <TimeGoes m={m} />}
        {ready(m.usage) && <TokensDay m={m} />}
        <Problems m={m} />
      </div>
      {ready(m.usage) && <CloseToBudget m={m} />}
    </div>
  );
}

export function OverTime() {
  const [range, setRange] = useState<Range>(DEFAULT_RANGE);
  const state: Loaded<Metrics> = useMetrics(range);
  return (
    <section aria-labelledby="over-h" className="space-y-3">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <h2 id="over-h" className="text-lg font-semibold">
          Over time
        </h2>
        <RangePicker range={range} onChange={setRange} />
      </div>
      {state.error && (
        <Notice kind="refused" title={state.error.tool ? `${state.error.tool} is down` : "The numbers can't be read"}>
          {state.error.message}. {state.data ? "Showing what was last read." : "Retrying."}
        </Notice>
      )}
      {state.loading && !state.data && <p className="text-muted">Loading…</p>}
      {state.data && <Charts m={state.data} />}
    </section>
  );
}
