import { useState, type ReactNode } from "react";
import type { Loaded } from "../hooks.ts";
import { useMetrics } from "../hooks.ts";
import {
  DEFAULT_RANGE,
  RANGES,
  blockedRows,
  budgetRows,
  compact,
  cycleBars,
  cycleAxisCap,
  budgetAxisMax,
  codeSpans,
  topReasons,
  utc,
  cycleShares,
  duration,
  gaps,
  unavailable,
  nowSummary,
  ready,
  type Metrics,
  type Range,
} from "../metrics.ts";
import type { TicketList } from "../model.ts";
import { chart } from "../style/tokens.ts";
import { go } from "../route.ts";
import { Badge, Notice, cn } from "./ui.tsx";
import { ChartFrame, DayBars, NameBars } from "./Charts.tsx";

function TicketLink({ id }: { id: string }) {
  return (
    <a
      href={`/tickets/${encodeURIComponent(id)}`}
      onClick={(e) => {
        if (e.metaKey || e.ctrlKey || e.shiftKey || e.button !== 0) return;
        e.preventDefault();
        go(`/tickets/${encodeURIComponent(id)}`);
      }}
      className="font-mono text-sm"
    >
      {id}
    </a>
  );
}

function Card({ title, value, children, glow }: { title: string; value: ReactNode; children?: ReactNode; glow?: string }) {
  return (
    <div className={cn("panel p-3", glow && "glow")} style={glow ? { ["--glow" as string]: glow } : undefined}>
      <p className="text-sm text-muted">{title}</p>
      <p className="text-2xl font-semibold">{value}</p>
      {children && <div className="mt-1 space-y-0.5 text-sm">{children}</div>}
    </div>
  );
}

/** The live part: agents and slots, the queue, tickets in review, blocked tickets with their reasons. */
export function Now({ list }: { list?: TicketList }) {
  const n = nowSummary(list);
  return (
    <section aria-labelledby="now-h" className="space-y-3">
      <h2 id="now-h" className="text-lg font-semibold">
        Now
      </h2>
      {!list && <p className="text-muted">Loading…</p>}
      {list && (
        <div className="grid gap-3 sm:grid-cols-2 lg:grid-cols-5">
          <Card title="Agents" value={n.agents}>
            <p className="text-muted">{n.inTurn} in a turn</p>
            {n.slots && (
              <p className="text-muted">
                slots {n.slots.used} of {n.slots.max ?? "?"}
              </p>
            )}
          </Card>
          <Card title="Queue" value={n.queue.length}>
            {n.queue.slice(0, 5).map((q) => (
              <p key={q} className="font-mono text-xs text-muted">
                {q}
              </p>
            ))}
            {n.queue.length > 5 && <p className="text-xs text-muted">and {n.queue.length - 5} more</p>}
          </Card>
          <Card title="In review" value={n.review.length}>
            {n.review.map((t) => (
              <p key={t.ticket}>
                <TicketLink id={t.ticket} />
              </p>
            ))}
          </Card>
          <div className="sm:col-span-2 lg:col-span-2">
            <Card title="Blocked" value={n.blocked.length} glow={n.blocked.length ? "var(--c-blocked)" : undefined}>
              {n.blocked.map((b) => (
                <p key={b.ticket}>
                  <Badge kind="blocked" /> <TicketLink id={b.ticket} /> <span className="text-muted">{b.reason}</span>
                </p>
              ))}
            </Card>
          </div>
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
      {hint && <p className="text-xs text-muted">{hint}</p>}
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

/** Text with `code` spans: the backticks don't reach the page. */
function Code({ text }: { text: string }) {
  return (
    <>
      {codeSpans(text).map(([t, code], i) =>
        code ? (
          <code key={i} className="font-mono text-fg">
            {t}
          </code>
        ) : (
          t
        ),
      )}
    </>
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
      note={`Input, output and cache written, as the Tokens figure above counts them (cache reads left out). A dash marks the limit of the agents that worked that day, added up (where their budget is in the record); it is left off when it is far above the usage, and the largest is ${compact(Math.max(0, ...days.map((d) => d.budget_tokens)))} (every day is in the table).`}
      table={{ head: ["day", "tokens", "in", "out", "cache write", "cache read", "budget"], rows: days.map((d) => [d.day, d.tokens, d.tokens_in, d.tokens_out, d.tokens_cache_write, d.tokens_cache_read, d.budget_tokens || "unknown"]) }}
    >
      <DayBars
        data={days.map((d) => ({ ...d, budget: d.budget_tokens || undefined }) as never)}
        limit="budget"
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
          <DayBars data={days as never} format={compact} height={160} series={[{ key: "tokens_cache_read", label: "cache read (not in Tokens)", color: chart.cacheRead }]} />
        </div>
      )}
    </ChartFrame>
  );
}

const hours = (h: number) => duration(h * 3600);

/** The charts over the range, from /api/metrics. */
export function Charts({ m }: { m: Metrics }) {
  const shares = cycleShares(m.cycle.tickets);
  const rawBars = cycleBars(m.cycle.tickets);
  const cap = cycleAxisCap(rawBars);
  const cut = cap === undefined ? [] : rawBars.filter((b) => b.agent + b.human + b.other > cap);
  const bars = rawBars.map((b) => ({ ...b, name: cap !== undefined && b.agent + b.human + b.other > cap ? `${b.ticket}\u00a0▸` : b.ticket }));
  const budget = budgetRows(m.usage.per_ticket);
  const noBudget = budget.filter((b) => !b.known).length;
  const blocked = blockedRows(m.blocked.by_kind);
  const totals = m.usage.totals;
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

      <div className="grid grid-cols-2 gap-3 lg:grid-cols-5">
        <Tile label="Tickets done" value={ready(m.throughput) ? m.throughput.total : "unknown"} />
        <Tile label="Median cycle time" value={ready(m.cycle) ? duration(m.cycle.median_cycle_s) : "unknown"} hint={ready(m.cycle) ? `of ${m.cycle.with_cycle ?? 0} tickets` : undefined} />
        <Tile label="Turns" value={ready(m.usage) ? compact(totals?.turns) : "unknown"} />
        <Tile label="Tokens" value={ready(m.usage) ? compact(totals?.tokens) : "unknown"} hint={ready(m.usage) ? "cache reads not counted" : undefined} />
        <Tile label="Messages refused by mime" value={ready(m.refusals.mime) ? m.refusals.mime.total : "unknown"} />
      </div>

      {gaps(m).length > 0 && (
        <details className="panel p-3 text-sm" open>
          <summary className="cursor-pointer font-semibold">What these numbers can't say ({gaps(m).length})</summary>
          <ul className="mt-2 list-disc space-y-1 pl-5 text-muted">
            {gaps(m).map((g) => (
              <li key={g}>{g}</li>
            ))}
          </ul>
        </details>
      )}

      <div className="grid items-start gap-4 lg:grid-cols-2">
        {ready(m.throughput) && (
          <ChartFrame id="throughput" title="Throughput: tickets done per day" note="Counted at a ticket's last done." table={{ head: ["day", "done"], rows: (m.throughput.per_day ?? []).map((d) => [d.day, d.done]) }}>
            <DayBars data={m.throughput.per_day ?? []} series={[{ key: "done", label: "tickets done", color: chart.done }]} />
          </ChartFrame>
        )}

        {ready(m.cycle) && (
          <ChartFrame
            id="cycle"
            title="Cycle time per ticket: agent time and waiting for the human"
            note={
              shares ? (
                <>
                  Of all the cycle time, the agent's turns are {Math.round(shares.agent * 100)}%, waiting for the human (answers and review) {Math.round(shares.human * 100)}%, the rest (queue, blocked, idle) {Math.round(shares.other * 100)}%.
                  {cut.length > 0 && ` The axis stops at ${cap} h so the others can be read; ${cut.length === 1 ? "a longer ticket runs" : `${cut.length} longer tickets run`} off it, marked ▸ (the full time is in the tooltip and the table).`}
                </>
              ) : (
                "No finished ticket with a known start in this range."
              )
            }
            table={{ head: ["ticket", "cycle", "agent", "human", "other", "start"], rows: (m.cycle.tickets ?? []).map((r) => [r.ticket, duration(r.cycle_s), duration(r.agent_s), duration(r.human_s), duration(r.other_s), r.start_basis]) }}
          >
            {bars.length > 0 && (
              <NameBars
                data={bars}
                format={hours}
                max={cap}
                width={Math.min(210, Math.max(110, Math.max(...bars.map((b) => b.name.length)) * 7.5 + 28))}
                series={[
                  { key: "agent", label: "agent time", color: chart.agent },
                  { key: "human", label: "waiting for the human", color: chart.human },
                  { key: "other", label: "queue and the rest", color: chart.other },
                ]}
              />
            )}
          </ChartFrame>
        )}

        {ready(m.usage) && (
          <>
            <TokensDay m={m} />
            <ChartFrame
              id="turns-day"
              title="Turns per day"
              note="A dash marks the turn limit of the agents that worked that day, added up; it is left off when it is far above the usage (every day is in the table)."
              table={{ head: ["day", "turns", "budget"], rows: (m.usage.per_day ?? []).map((d) => [d.day, d.turns, d.budget_turns || "unknown"]) }}
            >
              <DayBars data={(m.usage.per_day ?? []).map((d) => ({ ...d, budget: d.budget_turns || undefined }) as never)} limit="budget" series={[{ key: "turns", label: "turns", color: chart.turns }]} />
            </ChartFrame>
            <ChartFrame
              id="tokens-ticket"
              title="Tokens per ticket, against its budget"
              note={`Per cent of the budget, over the ticket's life in the record. The dashed line is the budget (100%), and the axis always reaches it.${noBudget ? ` ${noBudget} without a recorded budget are in the table only.` : ""}`}
              table={{ head: ["ticket", "tokens in range", "tokens in all", "budget", "state"], rows: (m.usage.per_ticket ?? []).map((t) => [t.ticket, t.tokens, t.tokens_total, t.budget_tokens ?? "unknown", t.state ?? ""]) }}
            >
              <NameBars
                data={budget.filter((b) => b.tokens !== undefined).map((b) => ({ name: b.ticket, tokens: b.tokens }))}
                series={[{ key: "tokens", label: "% of token budget", color: chart.tokensIn }]}
                format={(n) => `${n}%`}
                refX={100}
                max={budgetAxisMax(budget.map((b) => b.tokens))}
                stacked={false}
              />
            </ChartFrame>
            <ChartFrame
              id="turns-ticket"
              title="Turns per ticket, against its budget"
              note="Per cent of the turn budget. The dashed line is the budget (100%), and the axis always reaches it."
              table={{ head: ["ticket", "turns in range", "turns in all", "budget"], rows: (m.usage.per_ticket ?? []).map((t) => [t.ticket, t.turns, t.turns_total, t.budget_turns ?? "unknown"]) }}
            >
              <NameBars
                data={budget.filter((b) => b.turns !== undefined).map((b) => ({ name: b.ticket, turns: b.turns }))}
                series={[{ key: "turns", label: "% of turn budget", color: chart.turns }]}
                format={(n) => `${n}%`}
                refX={100}
                max={budgetAxisMax(budget.map((b) => b.turns))}
                stacked={false}
              />
            </ChartFrame>
          </>
        )}

        {ready(m.blocked) && (
          <ChartFrame id="blocked" title="Why tickets blocked" note="By the kind regisseur gave the block." table={{ head: ["kind", "meaning", "count"], rows: blocked.map((b) => [b.kind, b.label, b.count]) }}>
            {blocked.length === 0 ? <p className="py-6 text-center text-muted">Nothing blocked in this range.</p> : <NameBars data={blocked.map((b) => ({ name: b.label, count: b.count }))} series={[{ key: "count", label: "blocks", color: chart.blocked }]} width={190} />}
          </ChartFrame>
        )}

        {ready(m.failed_ready) && (
          <ChartFrame
            id="failed"
            title="Failed ready-for-review"
            note="check: regisseur's check of the pull request failed. nudge: the agent ended a turn with neither a question nor a ready-for-review."
            table={{ head: ["day", "check", "nudge", "accepted"], rows: (m.failed_ready.per_day ?? []).map((d) => [d.day, d.check, d.nudge, d.accepted]) }}
          >
            <DayBars
              data={m.failed_ready.per_day ?? []}
              series={[
                { key: "check", label: "check failed", color: chart.check },
                { key: "nudge", label: "nudge (no question, not ready)", color: chart.nudge },
              ]}
            />
          </ChartFrame>
        )}

        {ready(m.refusals.mime) && (
          <ChartFrame
            id="mime-refusals"
            title="Messages mime refused, per day"
            note={m.refusals.mime.by_reason?.length ? `Most often: ${topReasons(m.refusals.mime.by_reason)}. The full text of every reason is in the table.` : "None in this range."}
            table={{ head: ["reason", "count"], rows: (m.refusals.mime.by_reason ?? []).map((r) => [r.reason, r.count]) }}
          >
            <DayBars data={m.refusals.mime.per_day ?? []} series={[{ key: "refused", label: "refused", color: chart.refused }]} />
          </ChartFrame>
        )}

        <ChartFrame
          id="barre-refusals"
          title="Connections barre refused"
          note={<Code text={m.refusals.barre.note ?? "barre keeps no record yet: this shows only what its viewer still holds."} />}
          table={m.refusals.barre.per_day ? { head: ["day", "refused"], rows: m.refusals.barre.per_day.map((d) => [d.day, d.refused]) } : undefined}
        >
          {m.refusals.barre.available && m.refusals.barre.per_day ? (
            <>
              <p className="mb-1 text-sm">
                {m.refusals.barre.total ?? 0} refused since {m.refusals.barre.since ? utc(m.refusals.barre.since) : "barre's earliest kept line"} (what it keeps, not the {m.range}).
              </p>
              <DayBars data={m.refusals.barre.per_day} series={[{ key: "refused", label: "refused", color: chart.refused }]} height={160} />
            </>
          ) : (
            <p className="py-4 text-muted">barre can't be read: {m.refusals.barre.error ?? "unknown"}.</p>
          )}
        </ChartFrame>
      </div>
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
