import { useState } from "react";
import { prLabel, plural, utc } from "../metrics.ts";
import { slotCount, waitReason, agentStatus, parkedOf, wakeFailingOf, attention, isDraft, proposedBy, splitTickets, waiting, ApiError, type Agent, type Ticket, type TicketList } from "../model.ts";
import type { Loaded } from "../hooks.ts";
import { Badge, Link, MEANING, Notice, cn, time } from "./ui.tsx";
import { inline } from "../markdown.tsx";
import { go, pageHref } from "../route.ts";
import { getInstance } from "../instance.ts";
import { isLeadTicket, runningLeads, withoutRunningLead } from "../lead.ts";
import { firstLines } from "../text.ts";
import { roleChoices } from "../ticketForm.ts";
import * as write from "../write.ts";
import { TicketForm, keptFields } from "./NewTicket.tsx";
import { Waiting, WriteError } from "./Actions.tsx";

function Meter({ label, used, max }: { label: string; used: number; max?: number | null }) {
  const over = max ? used / max : 0;
  return (
    <span className="whitespace-nowrap font-mono text-xs text-muted">
      {label} <span className={over >= 0.9 ? "text-refused" : "text-fg"}>{used.toLocaleString()}</span>
      {max ? <> / {max.toLocaleString()}</> : null}
    </span>
  );
}

/** `showHost`: the listing has more than one host, so which one it is on is worth saying. */
export function AgentLine({ a, showHost = false }: { a: Agent; showHost?: boolean }) {
  const st = agentStatus(a);
  const parked = parkedOf(a);
  const wf = wakeFailingOf(a);
  return (
    <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
      <span className="font-mono text-xs">
        {a.role} <span className="text-muted">{a.vm}</span>
      </span>
      {showHost && a.host && <span className="text-xs text-muted">on {a.host}</span>}
      {parked && wf ? (
        <Badge kind="cant-wake">{["parked · can't wake", wf.since && `since ${time(wf.since).slice(0, 5)}`].filter(Boolean).join(" ")}</Badge>
      ) : parked ? (
        <Badge kind="quiet">{["parked", parked.since && `since ${time(parked.since).slice(0, 5)}`].filter(Boolean).join(" ")}{parked.reason ? ` · ${parked.reason}` : ""}</Badge>
      ) : st.blocked ? <Badge kind="blocked" /> : a.in_turn ? <Badge kind="active">in a turn</Badge> : <Badge kind="quiet">waiting</Badge>}
      <Meter label="turns" used={a.turns} max={a.budget?.turns} />
      <Meter label="tokens" used={a.tokens} max={a.budget?.tokens} />
      {wf && <span className="text-xs text-muted [overflow-wrap:anywhere]">{wf.error}</span>}
      {st.reason && <span className="text-xs text-muted">{st.reason}</span>}
    </div>
  );
}

export function TicketCard({ t, cap }: { t: Ticket; cap?: number | null }) {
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
      className={cn("panel glow arrive min-w-0 p-3 [overflow-wrap:anywhere]", kind === "quiet" && "!shadow-none")}
      style={{ ["--glow" as string]: kind === "question" || kind === "review" || kind === "blocked" ? m.glow : "transparent" }}
    >
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div className="min-w-0">
          <a
            href={pageHref(`/tickets/${encodeURIComponent(t.ticket)}`)}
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
          <WaitReason t={t} cap={cap} />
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
          pull request: <Link href={t.pull_request}>{prLabel(t.pull_request)}</Link>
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

/** A finished ticket: one quiet row, no glow, opening its ticket view. Every row has the same three lines. */
export function FinishedRow({ t, lead }: { t: Ticket; lead?: boolean }) {
  return (
    <li className="space-y-0.5 border-b border-line px-3 py-2 text-sm text-muted">
      <div className="flex items-baseline justify-between gap-3">
        <a href={pageHref(`/tickets/${encodeURIComponent(t.ticket)}`)} onClick={go_(t.ticket)} className="min-w-0 break-all font-mono">
          {t.ticket}
        </a>
        <span className="flex shrink-0 gap-1">
          {lead && <span className="chip">lead</span>}
          <span className="chip">{t.state}</span>
        </span>
      </div>
      <p className="truncate" title={t.title ?? undefined}>
        {t.title || "\u00a0"}
      </p>
      <p className="flex flex-wrap items-center gap-x-3 gap-y-0.5 text-xs">
        <span className="font-mono">{t.pull_request ? <Link href={t.pull_request}>{prLabel(t.pull_request)}</Link> : "no pull request"}</span>
        <time dateTime={t.finished ?? undefined}>{utc(t.finished) || "finish time unknown"}</time>
        <span className="font-mono">{t.turns ? plural(t.turns, "turn") : "no turns"}</span>
        <span className="font-mono">{t.tokens ? plural(t.tokens, "token") : "no tokens"}</span>
      </p>
    </li>
  );
}

/** The header's chip: slots used, of the total, across every host and instance. Without host numbers (an older regisseur), the instance's own. */
export function Slots({ list }: { list?: TicketList }) {
  if (!list?.slots) return null;
  const all = slotCount(list.slots);
  return (
    <span className="chip" title={all ? "slots in use, of all the slots: every agent of every instance, on every host" : "agents running, of the slots"}>
      slots {all ? `${all.used} / ${all.total}` : `${list.slots.used} / ${list.slots.max ?? "?"}`}
      {list.slots.parked ? <span className="text-muted">· {list.slots.parked} parked</span> : null}
      {list.queue && list.queue.length > 0 && <span className="text-muted">· {list.queue.length} queued</span>}
    </span>
  );
}

/** Why a queued ticket isn't starting, where its state shows. */
export function WaitReason({ t, cap }: { t: Ticket; cap?: number | null }) {
  const why = waitReason(t, getInstance(), cap);
  return why ? <span className="text-sm text-muted">{why}</span> : null;
}

/** The finished tickets, the latest few, with a way to show the rest. */
export function Finished({ tickets, shown = FINISHED_SHOWN, choices }: { tickets: Ticket[]; shown?: number; choices?: TicketList["choices"] }) {
  const [all, setAll] = useState(false);
  if (tickets.length === 0) return null;
  const rows = all ? tickets : tickets.slice(0, shown);
  return (
    <section aria-labelledby="finished-h" className="min-w-0 space-y-1 opacity-80">
      <h3 id="finished-h" className="text-sm font-semibold text-muted">
        Finished <span className="font-normal">({tickets.length})</span>
      </h3>
      <ul aria-labelledby="finished-h">
        {rows.map((t) => (
          <FinishedRow key={t.ticket} t={t} lead={isLeadTicket(t, choices)} />
        ))}
      </ul>
      {tickets.length > shown && (
        <button type="button" className="btn" aria-expanded={all} onClick={() => setAll(!all)}>
          {all ? `Show only the last ${shown}` : `Show the other ${tickets.length - shown}`}
        </button>
      )}
    </section>
  );
}

const FINISHED_SHOWN = 5;

/** "proposed by worker:cfb213e9, on <ticket>", for a ticket an agent proposed. */
export function ProposedBy({ t }: { t: Ticket }) {
  const p = proposedBy(t);
  if (!p) return null;
  return (
    <p className="text-xs text-muted">
      proposed by <span className="font-mono">{p.by}</span>
      {p.on && (
        <>
          {", on "}
          <a
            href={pageHref(`/tickets/${encodeURIComponent(p.on)}`)}
            onClick={(e) => {
              if (e.metaKey || e.ctrlKey || e.shiftKey || e.button !== 0) return;
              e.preventDefault();
              go(`/tickets/${encodeURIComponent(p.on!)}`);
            }}
            className="font-mono"
          >
            {p.on}
          </a>
        </>
      )}
    </p>
  );
}

/** What can be done with a draft: Queue, Edit, Discard (after a confirmation). Queue and Discard are writes through the web app; the change comes back by the stream. `discarded` is called once the file is gone. */
export function DraftActions({ ticket, edit, discarded }: { ticket: string; edit: () => void; discarded?: () => void }) {
  const [asking, setAsking] = useState(false);
  const [busy, setBusy] = useState<"queue" | "discard">();
  const [error, setError] = useState<ApiError>();
  const run = async (what: "queue" | "discard") => {
    setBusy(what);
    setError(undefined);
    try {
      await (what === "queue" ? write.queueTicket(ticket) : write.discardTicket(ticket));
      setAsking(false);
      if (what === "discard") discarded?.();
    } catch (e) {
      setError(e instanceof ApiError ? e : new ApiError(e instanceof Error ? e.message : String(e)));
    } finally {
      setBusy(undefined);
    }
  };
  return (
    <>
      {error && <WriteError error={error} />}
      {!asking ? (
        <div className="flex flex-wrap gap-2">
          <button type="button" className="btn" disabled={!!busy} onClick={() => void run("queue")}>
            {busy === "queue" ? "Queueing…" : "Queue"}
          </button>
          <button type="button" className="btn" disabled={!!busy} onClick={edit}>
            Edit
          </button>
          <button type="button" className={cn("btn", "btn-danger")} disabled={!!busy} onClick={() => setAsking(true)}>
            Discard
          </button>
        </div>
      ) : (
        <div role="alertdialog" aria-labelledby={`discard-${ticket}`} className="space-y-2 rounded-md border border-line p-2">
          <p id={`discard-${ticket}`} className="text-sm">
            Discard <span className="font-mono">{ticket}</span>? Its file is deleted from the work repo, and the id can't be used again.
          </p>
          <div className="flex gap-2">
            <button type="button" className={cn("btn", "btn-danger")} disabled={!!busy} onClick={() => void run("discard")}>
              {busy === "discard" ? "Discarding…" : "Discard it"}
            </button>
            <button type="button" className="btn" disabled={!!busy} onClick={() => setAsking(false)}>
              Keep it
            </button>
          </div>
        </div>
      )}
    </>
  );
}

export { firstLines };

/** A draft, short: who and what, the first two lines of its text, and what can be done with it. */
export function DraftCard({ t, edit }: { t: Ticket; edit: () => void }) {
  const lines = firstLines(t.text);
  return (
    <li className="panel arrive min-w-0 space-y-2 p-3 [overflow-wrap:anywhere]">
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div className="min-w-0">
          <a href={pageHref(`/tickets/${encodeURIComponent(t.ticket)}`)} onClick={go_(t.ticket)} className="font-mono text-sm font-semibold">
            {t.ticket}
          </a>
          {t.title && <p className="text-sm">{t.title}</p>}
          <ProposedBy t={t} />
        </div>
        <span className="chip">draft</span>
      </div>
      {lines && <p className="line-clamp-2 whitespace-pre-line text-sm text-muted">{inline(lines)}</p>}
      <DraftActions ticket={t.ticket} edit={edit} />
    </li>
  );
}

/** The drafts, above the queue: those written in the app and those written by hand in the work repo. Edit opens the ticket view in edit mode. */
export function Drafts({ drafts }: { drafts: Ticket[] }) {
  if (drafts.length === 0) return null;
  return (
    <section aria-labelledby="drafts-h" className="min-w-0 space-y-2">
      <h3 id="drafts-h" className="text-sm font-semibold text-muted">
        Drafts <span className="font-normal">({drafts.length})</span>
      </h3>
      <ul className="space-y-3">
        {drafts.map((t) => (
          <DraftCard key={t.ticket} t={t} edit={() => go(`/tickets/${encodeURIComponent(t.ticket)}?edit`)} />
        ))}
      </ul>
    </section>
  );
}

/** The tickets that aren't finished: the drafts first, then the rest. */
export function Tickets({ state }: { state: Loaded<TicketList> }) {
  const { data, error, loading } = state;
  const [creating, setCreating] = useState(() => keptFields() !== undefined);
  const lead = runningLeads(data?.tickets ?? [], data?.choices).length > 0;
  const all = splitTickets(withoutRunningLead(data?.tickets ?? [], data?.choices)).open;
  const drafts = all.filter(isDraft);
  const open = all.filter((t) => !isDraft(t));
  return (
    <section aria-labelledby="tickets-h" className="min-w-0 space-y-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h2 id="tickets-h" className="text-lg font-semibold">
          Tickets
        </h2>
        {!creating && roleChoices(data?.choices).form && (
          <button type="button" className="btn" onClick={() => setCreating(true)}>
            New ticket
          </button>
        )}
      </div>
      {lead && (
        <p className="text-sm">
          <a
            href={pageHref("/lead")}
            onClick={(e) => {
              if (e.metaKey || e.ctrlKey || e.shiftKey || e.button !== 0) return;
              e.preventDefault();
              go("/lead");
            }}
          >
            Lead running · open
          </a>
        </p>
      )}
      {creating && <TicketForm choices={data?.choices} done={() => setCreating(false)} cancel={() => setCreating(false)} />}
      {error && (
        <Notice kind="refused" title={error.tool ? `${error.tool} is down` : "Tickets can't be read"}>
          {error.message}. {data ? "Showing what was last seen." : "Retrying."}
        </Notice>
      )}
      {loading && !data && <p className="text-muted">Loading…</p>}
      <Drafts drafts={drafts} />
      {data && open.length === 0 && drafts.length === 0 && <p className="text-muted">No open tickets.</p>}
      <ul className="space-y-3">{open.map((t) => <TicketCard key={t.ticket} t={t} cap={data?.slots?.max} />)}</ul>
    </section>
  );
}

/** The Tickets page: what waits for you, the open tickets, the finished ones. Not the feed: that is the Graph page's Activity. */
export function TicketsPage({ state, now }: { state: Loaded<TicketList>; now: number }) {
  return (
    <div className="space-y-6">
      <Waiting items={waiting(state.data?.tickets ?? [], now)} />
      <div className="space-y-6">
        <Tickets state={state} />
        <Finished tickets={splitTickets(state.data?.tickets ?? []).finished} choices={state.data?.choices} />
      </div>
    </div>
  );
}
