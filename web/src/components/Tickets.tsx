import { useState } from "react";
import { prLabel, plural, utc } from "../metrics.ts";
import { slotCount, waitReason, agentStatus, parkedOf, wakeFailingOf, attention, proposedBy, scheduleOf, ApiError, type Agent, type Ticket, type TicketList } from "../model.ts";
import type { Loaded } from "../hooks.ts";
import { Badge, Link, MEANING, Moment, Notice, cn } from "./ui.tsx";
import { inline } from "../markdown.tsx";
import { go, pageHref } from "../route.ts";
import { getInstance } from "../instance.ts";
import { isLeadTicket } from "../lead.ts";
import { firstLines } from "../text.ts";
import { roleChoices } from "../ticketForm.ts";
import { when, type Schedule } from "../schedules.ts";
import * as write from "../write.ts";
import { TicketForm, keptFields } from "./NewTicket.tsx";
import { WriteError } from "./Actions.tsx";
import { board, leadsWord, ticketPath } from "../board.ts";
import type { Room } from "../rooms.ts";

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
        <Badge kind="cant-wake">parked · can't wake{wf.since && <> since <Moment at={wf.since} /></>}</Badge>
      ) : parked ? (
        <Badge kind="quiet">parked{parked.since && <> since <Moment at={parked.since} /></>}{parked.reason ? ` · ${parked.reason}` : ""}</Badge>
      ) : st.blocked ? <Badge kind="blocked" /> : a.in_turn ? <Badge kind="active">in a turn</Badge> : <Badge kind="quiet">waiting</Badge>}
      <Meter label="turns" used={a.turns} max={a.budget?.turns} />
      <Meter label="tokens" used={a.tokens} max={a.budget?.tokens} />
      {wf && <span className="text-xs text-muted [overflow-wrap:anywhere]">{wf.error}</span>}
      {st.reason && <span className="text-xs text-muted">{st.reason}</span>}
    </div>
  );
}

export function TicketCard({ t, cap, rooms }: { t: Ticket; cap?: number | null; rooms?: Room[] }) {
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
            href={pageHref(ticketPath(t, rooms))}
            onClick={go_(ticketPath(t, rooms))}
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

function go_(to: string) {
  return (e: React.MouseEvent) => {
    if (e.metaKey || e.ctrlKey || e.shiftKey || e.button !== 0) return;
    e.preventDefault();
    go(to);
  };
}

/** A finished ticket: one quiet row, no glow, opening its ticket view. Every row has the same three lines. */
export function FinishedRow({ t, lead, rooms }: { t: Ticket; lead?: boolean; rooms?: Room[] }) {
  return (
    <li className="space-y-0.5 border-b border-line px-3 py-2 text-sm text-muted">
      <div className="flex items-baseline justify-between gap-3">
        <a href={pageHref(ticketPath(t, rooms))} onClick={go_(ticketPath(t, rooms))} className="min-w-0 break-all font-mono">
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
      {scheduleOf(t) && t.reason && <p className="text-xs [overflow-wrap:anywhere]">{t.reason}</p>}
      <p className="flex flex-wrap items-center gap-x-3 gap-y-0.5 text-xs">
        <span className="font-mono">{t.pull_request ? <Link href={t.pull_request}>{prLabel(t.pull_request)}</Link> : "no pull request"}</span>
        <time dateTime={t.finished ?? undefined}>{utc(t.finished) || "finish time unknown"}</time>
        <span className="font-mono">{t.turns ? plural(t.turns, "turn") : "no turns"}</span>
        <span className="font-mono">{t.tokens ? plural(t.tokens, "token") : "no tokens"}</span>
        {scheduleOf(t) && <span><MadeBy name={scheduleOf(t)!} /></span>}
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
export function Finished({ tickets, shown = FINISHED_SHOWN, choices, rooms }: { tickets: Ticket[]; shown?: number; choices?: TicketList["choices"]; rooms?: Room[] }) {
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
          <FinishedRow key={t.ticket} t={t} lead={isLeadTicket(t, choices)} rooms={rooms} />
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

/** "made by schedule <name>", linking to the schedule's page. */
export function MadeBy({ name }: { name: string }) {
  const to = `/tickets/schedules/${encodeURIComponent(name)}`;
  return (
    <>
      made by schedule{" "}
      <a href={pageHref(to)} onClick={go_(to)} className="font-mono">
        {name}
      </a>
    </>
  );
}

/** "proposed by worker:cfb213e9, on <ticket>", for a ticket an agent proposed; "made by schedule <name>" for a scheduled one. */
export function ProposedBy({ t }: { t: Ticket }) {
  const p = proposedBy(t);
  if (!p) return null;
  const schedule = scheduleOf(t);
  if (schedule) return <p className="text-xs text-muted"><MadeBy name={schedule} /></p>;
  return (
    <p className="text-xs text-muted">
      proposed by <span className="font-mono">{p.by}</span>
      {p.on && (
        <>
          {", on "}
          <a
            href={pageHref(`/messages/${encodeURIComponent(p.on)}`)}
            onClick={(e) => {
              if (e.metaKey || e.ctrlKey || e.shiftKey || e.button !== 0) return;
              e.preventDefault();
              go(`/messages/${encodeURIComponent(p.on!)}`);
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
export function DraftCard({ t, edit, rooms }: { t: Ticket; edit: () => void; rooms?: Room[] }) {
  const lines = firstLines(t.text);
  return (
    <li className="panel arrive min-w-0 space-y-2 p-3 [overflow-wrap:anywhere]">
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div className="min-w-0">
          <a href={pageHref(ticketPath(t, rooms))} onClick={go_(ticketPath(t, rooms))} className="font-mono text-sm font-semibold">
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
export function Drafts({ drafts, rooms }: { drafts: Ticket[]; rooms?: Room[] }) {
  if (drafts.length === 0) return null;
  return (
    <section aria-labelledby="drafts-h" className="min-w-0 space-y-2">
      <h3 id="drafts-h" className="text-sm font-semibold text-muted">
        Drafts <span className="font-normal">({drafts.length})</span>
      </h3>
      <ul className="space-y-3">
        {drafts.map((t) => (
          <DraftCard key={t.ticket} t={t} rooms={rooms} edit={() => go(ticketPath(t, rooms, { edit: true }))} />
        ))}
      </ul>
    </section>
  );
}

/** A running or in-review ticket, one line: id, title, state, its agent's state, its pull request. The line opens the conversation. */
export function RunningRow({ t, cap, rooms }: { t: Ticket; cap?: number | null; rooms?: Room[] }) {
  const a = (t.agents ?? [])[0];
  const kind = attention(t);
  return (
    <li className="border-b border-line px-3 py-2 text-sm">
      <div className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1">
        <a href={pageHref(ticketPath(t, rooms))} onClick={go_(ticketPath(t, rooms))} className="min-w-0 [overflow-wrap:anywhere]">
          <span className="font-mono font-semibold">{t.ticket}</span>
          {t.title && <span className="ml-2">{t.title}</span>}
        </a>
        <span className="flex flex-wrap items-center gap-2">
          {kind === "question" && <Badge kind="question" />}
          <WaitReason t={t} cap={cap} />
          <span className="chip">{t.error ? "invalid" : t.state ?? "unknown"}</span>
        </span>
      </div>
      <p className="mt-0.5 flex flex-wrap items-center gap-x-3 text-xs text-muted">
        {t.error ? <span>{t.error}</span> : a ? <AgentLine a={a} /> : <span>no agent</span>}
        {t.pull_request && <Link href={t.pull_request}>{prLabel(t.pull_request)}</Link>}
        {scheduleOf(t) && <span><MadeBy name={scheduleOf(t)!} /></span>}
      </p>
    </li>
  );
}

function Group({ id, title, count, children }: { id: string; title: string; count: number; children: React.ReactNode }) {
  if (count === 0) return null;
  return (
    <section aria-labelledby={id} className="min-w-0 space-y-2">
      <h3 id={id} className="text-sm font-semibold text-muted">
        {title} <span className="font-normal">({count})</span>
      </h3>
      {children}
    </section>
  );
}

/** The queued tickets, in the order they will start. When every slot is taken, each says it waits for one. */
function QueuedRow({ t, n, cap, rooms }: { t: Ticket; n: number; cap?: number | null; rooms?: Room[] }) {
  return (
    <li className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1 border-b border-line px-3 py-2 text-sm">
      <a href={pageHref(ticketPath(t, rooms))} onClick={go_(ticketPath(t, rooms))} className="min-w-0 [overflow-wrap:anywhere]">
        <span className="text-muted">{n}.</span> <span className="font-mono font-semibold">{t.ticket}</span>
        {t.title && <span className="ml-2">{t.title}</span>}
      </a>
      <span className="flex items-center gap-2">
        <WaitReason t={t} cap={cap} />
        <span className="chip">queued</span>
      </span>
    </li>
  );
}

/** The schedules, one row each: its name, when in words, the next run, and a chip for a paused one. The row opens the schedule's page. */
export function Recurring({ schedules }: { schedules: Schedule[] }) {
  if (schedules.length === 0) return null;
  return (
    <Group id="recurring-h" title="Recurring" count={schedules.length}>
      <ul aria-labelledby="recurring-h">
        {[...schedules].sort((a, b) => a.name.localeCompare(b.name)).map((s) => (
          <li key={s.name} className="border-b border-line px-3 py-2 text-sm">
            <div className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1">
              <a href={pageHref(`/tickets/schedules/${encodeURIComponent(s.name)}`)} onClick={go_(`/tickets/schedules/${encodeURIComponent(s.name)}`)} className="min-w-0 [overflow-wrap:anywhere]">
                <span className="font-mono font-semibold">{s.name}</span>
                {s.title && <span className="ml-2">{s.title}</span>}
              </a>
              {s.paused && <span className="chip">paused</span>}
              {s.error && <span className="chip">invalid</span>}
            </div>
            <p className="mt-0.5 flex flex-wrap items-center gap-x-3 text-xs text-muted">
              {s.error ? (
                <span className="[overflow-wrap:anywhere]">{s.error}</span>
              ) : (
                <>
                  <span>{when(s)}</span>
                  {!s.paused && <span>{s.next ? <>next run <Moment at={s.next} utc /></> : "no next run"}</span>}
                </>
              )}
            </p>
          </li>
        ))}
      </ul>
    </Group>
  );
}

/** The board: drafts, the queue, what runs, then the new-ticket form. Leads are conversations: a count linking to Messages. */
export function Tickets({ state, rooms, schedules }: { state: Loaded<TicketList>; rooms?: Room[]; schedules?: Loaded<Schedule[]> }) {
  const { data, error, loading } = state;
  const [creating, setCreating] = useState(() => keptFields() !== undefined);
  const [creatingSchedule, setCreatingSchedule] = useState(() => keptFields(undefined, true) !== undefined);
  const b = board(data?.tickets ?? [], data?.queue, data?.choices);
  const cap = data?.slots?.max;
  return (
    <section aria-labelledby="tickets-h" className="min-w-0 space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h2 id="tickets-h" className="text-lg font-semibold">
          Tickets
        </h2>
        {!creating && !creatingSchedule && roleChoices(data?.choices).form && (
          <span className="flex flex-wrap gap-2">
            <button type="button" className="btn" onClick={() => setCreating(true)}>
              New ticket
            </button>
            <button type="button" className="btn" onClick={() => setCreatingSchedule(true)}>
              New schedule
            </button>
          </span>
        )}
      </div>
      {creating && <TicketForm choices={data?.choices} done={() => setCreating(false)} cancel={() => setCreating(false)} />}
      {creatingSchedule && <TicketForm choices={data?.choices} schedule={{}} done={() => setCreatingSchedule(false)} cancel={() => setCreatingSchedule(false)} />}
      {error && (
        <Notice kind="refused" title={error.tool ? `${error.tool} is down` : "Tickets can't be read"}>
          {error.message}. {data ? "Showing what was last seen." : "Retrying."}
        </Notice>
      )}
      {loading && !data && <p className="text-muted">Loading…</p>}
      <Group id="drafts-h" title="Drafts" count={b.drafts.length}>
        <ul className="space-y-3">
          {b.drafts.map((t) => (
            <DraftCard key={t.ticket} t={t} rooms={rooms} edit={() => go(ticketPath(t, rooms, { edit: true }))} />
          ))}
        </ul>
      </Group>
      <Group id="queued-h" title="Queued" count={b.queued.length}>
        <ul aria-labelledby="queued-h">
          {b.queued.map((t, i) => (
            <QueuedRow key={t.ticket} t={t} n={i + 1} cap={cap} rooms={rooms} />
          ))}
        </ul>
      </Group>
      <Group id="running-h" title="Running and in review" count={b.running.length}>
        <ul aria-labelledby="running-h">
          {b.running.map((t) => (
            <RunningRow key={t.ticket} t={t} cap={cap} rooms={rooms} />
          ))}
        </ul>
      </Group>
      <Recurring schedules={schedules?.data ?? []} />
      {b.leads > 0 && (
        <p className="text-sm">
          <a
            href={pageHref("/messages")}
            onClick={(e) => {
              if (e.metaKey || e.ctrlKey || e.shiftKey || e.button !== 0) return;
              e.preventDefault();
              go("/messages");
            }}
          >
            {leadsWord(b.leads)}
          </a>
        </p>
      )}
      {data && b.drafts.length + b.queued.length + b.running.length === 0 && b.finished.length === 0 && b.leads === 0 && !(schedules?.data?.length) && <p className="text-muted">No tickets.</p>}
    </section>
  );
}

/** The Tickets page: the planning board, then the finished tickets. What waits for you is in Messages. */
export function TicketsPage({ state, rooms, schedules }: { state: Loaded<TicketList>; rooms?: Room[]; schedules?: Loaded<Schedule[]> }) {
  return (
    <div className="space-y-6">
      <Tickets state={state} rooms={rooms} schedules={schedules} />
      <Finished tickets={board(state.data?.tickets ?? [], state.data?.queue, state.data?.choices).finished} choices={state.data?.choices} rooms={rooms} />
    </div>
  );
}
