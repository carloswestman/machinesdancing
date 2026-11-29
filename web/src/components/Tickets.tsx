import { agentStatus, attention, splitTickets, type Agent, type Ticket, type TicketList } from "../model.ts";
import type { Loaded } from "../hooks.ts";
import { Badge, Link, MEANING, Notice, cn } from "./ui.tsx";
import { go } from "../route.ts";

function Meter({ label, used, max }: { label: string; used: number; max?: number | null }) {
  const over = max ? used / max : 0;
  return (
    <span className="whitespace-nowrap font-mono text-xs text-muted">
      {label} <span className={over >= 0.9 ? "text-refused" : "text-fg"}>{used.toLocaleString()}</span>
      {max ? <> / {max.toLocaleString()}</> : null}
    </span>
  );
}

export function AgentLine({ a }: { a: Agent }) {
  const st = agentStatus(a);
  return (
    <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
      <span className="font-mono text-xs">
        {a.role} <span className="text-muted">{a.vm}</span>
      </span>
      {st.blocked ? <Badge kind="blocked" /> : a.in_turn ? <Badge kind="active">in a turn</Badge> : <Badge kind="quiet">waiting</Badge>}
      <Meter label="turns" used={a.turns} max={a.budget?.turns} />
      <Meter label="tokens" used={a.tokens} max={a.budget?.tokens} />
      {st.reason && <span className="text-xs text-muted">{st.reason}</span>}
    </div>
  );
}

export function TicketCard({ t }: { t: Ticket }) {
  const kind = attention(t);
  const m = MEANING[kind];
  if (t.error) {
    return (
      <li className="panel p-3">
        <p className="font-mono text-sm">{t.ticket}</p>
        <p className="mt-1 text-sm text-refused">✕ invalid ticket: {t.error}</p>
      </li>
    );
  }
  return (
    <li
      className={cn("panel glow arrive p-3", kind === "quiet" && "!shadow-none")}
      style={{ ["--glow" as string]: kind === "question" || kind === "blocked" ? m.glow : "transparent" }}
    >
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div className="min-w-0">
          <a
            href={`/tickets/${encodeURIComponent(t.ticket)}`}
            onClick={(e) => {
              if (e.metaKey || e.ctrlKey || e.shiftKey || e.button !== 0) return;
              e.preventDefault();
              go(`/tickets/${encodeURIComponent(t.ticket)}`);
            }}
            className="font-mono text-sm font-semibold"
          >
            {t.ticket}
          </a>
          {t.title && <p className="text-sm text-fg">{t.title}</p>}
        </div>
        <div className="flex flex-wrap items-center gap-2">
          {kind === "question" && <Badge kind="question" />}
          <span className="chip">{t.state ?? "unknown"}</span>
        </div>
      </div>
      {t.reason && <p className="mt-1 text-sm text-muted">{t.reason}</p>}
      <div className="mt-2 space-y-1">
        {(t.agents ?? []).map((a) => (
          <AgentLine key={a.vm} a={a} />
        ))}
        {(t.agents ?? []).length === 0 && <p className="text-xs text-muted">no agent</p>}
      </div>
      {t.pull_request && (
        <p className="mt-2 text-sm">
          pull request: <Link href={t.pull_request} />
        </p>
      )}
    </li>
  );
}

function go_(id: string) {
  return (e: React.MouseEvent) => {
    if (e.metaKey || e.ctrlKey || e.shiftKey || e.button !== 0) return;
    e.preventDefault();
    go(`/tickets/${encodeURIComponent(id)}`);
  };
}

/** A finished ticket: one quiet row, no glow, opening its ticket view. */
export function FinishedRow({ t }: { t: Ticket }) {
  const when = t.finished ? new Date(t.finished) : undefined;
  return (
    <li className="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1 border-b border-line px-3 py-2 text-sm text-muted">
      <div className="min-w-0">
        <a href={`/tickets/${encodeURIComponent(t.ticket)}`} onClick={go_(t.ticket)} className="font-mono">
          {t.ticket}
        </a>
        {t.title && <span className="ml-2">{t.title}</span>}
      </div>
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-xs">
        <span className="chip">{t.state}</span>
        {t.pull_request && <Link href={t.pull_request} />}
        {when && !Number.isNaN(when.getTime()) && <time dateTime={t.finished ?? undefined}>{when.toLocaleString()}</time>}
        {t.turns ? <span className="font-mono">{t.turns} turns</span> : null}
        {t.tokens ? <span className="font-mono">{t.tokens.toLocaleString()} tokens</span> : null}
      </div>
    </li>
  );
}

export function Slots({ list }: { list?: TicketList }) {
  if (!list?.slots) return null;
  return (
    <span className="chip" title="agents running, of the slots">
      slots {list.slots.used} / {list.slots.max ?? "?"}
      {list.queue && list.queue.length > 0 && <span className="text-muted">· {list.queue.length} queued</span>}
    </span>
  );
}

export function Tickets({ state }: { state: Loaded<TicketList> }) {
  const { data, error, loading } = state;
  const { open, finished } = splitTickets(data?.tickets ?? []);
  return (
    <section aria-labelledby="tickets-h" className="space-y-3">
      <h2 id="tickets-h" className="text-lg font-semibold">
        Tickets
      </h2>
      {error && (
        <Notice kind="refused" title={error.tool ? `${error.tool} is down` : "Tickets can't be read"}>
          {error.message}. {data ? "Showing what was last seen." : "Retrying."}
        </Notice>
      )}
      {loading && !data && <p className="text-muted">Loading…</p>}
      {data && open.length === 0 && <p className="text-muted">No tickets that aren't finished.</p>}
      <ul className="space-y-3">{open.map((t) => <TicketCard key={t.ticket} t={t} />)}</ul>
      {finished.length > 0 && (
        <div className="space-y-1 pt-4 opacity-80">
          <h3 id="finished-h" className="text-sm font-semibold text-muted">
            Finished
          </h3>
          <ul aria-labelledby="finished-h">
            {finished.map((t) => (
              <FinishedRow key={t.ticket} t={t} />
            ))}
          </ul>
        </div>
      )}
    </section>
  );
}
