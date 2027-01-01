import { useState } from "react";
import { ApiError, type TicketList } from "../model.ts";
import { Markdown } from "../markdown.tsx";
import { when, type Schedule, type ScheduleRun } from "../schedules.ts";
import * as write from "../write.ts";
import { go, pageHref } from "../route.ts";
import { WriteError } from "./Actions.tsx";
import { Moment, cn } from "./ui.tsx";
import { TicketForm } from "./NewTicket.tsx";
import type { Loaded } from "../hooks.ts";

function AppLink({ to, children, className }: { to: string; children: React.ReactNode; className?: string }) {
  return (
    <a
      href={pageHref(to)}
      className={className}
      onClick={(e) => {
        if (e.metaKey || e.ctrlKey || e.shiftKey || e.button !== 0) return;
        e.preventDefault();
        go(to);
      }}
    >
      {children}
    </a>
  );
}

/** What can be done with a schedule: Edit, Pause or Resume, Delete (after a confirmation). The change comes back by the stream. */
function ScheduleActions({ s, edit }: { s: Schedule; edit: () => void }) {
  const [asking, setAsking] = useState(false);
  const [busy, setBusy] = useState<"pause" | "delete">();
  const [error, setError] = useState<ApiError>();
  const run = async (what: "pause" | "delete") => {
    setBusy(what);
    setError(undefined);
    try {
      if (what === "delete") {
        await write.deleteSchedule(s.name);
        go("/tickets");
      } else {
        await (s.paused ? write.resumeSchedule(s.name) : write.pauseSchedule(s.name));
      }
      setAsking(false);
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
          {!s.error && (
            <button type="button" className="btn" disabled={!!busy} onClick={edit}>
              Edit
            </button>
          )}
          {!s.error && (
            <button type="button" className="btn" disabled={!!busy} onClick={() => void run("pause")}>
              {busy === "pause" ? (s.paused ? "Resuming…" : "Pausing…") : s.paused ? "Resume" : "Pause"}
            </button>
          )}
          <button type="button" className={cn("btn", "btn-danger")} disabled={!!busy} onClick={() => setAsking(true)}>
            Delete
          </button>
        </div>
      ) : (
        <div role="alertdialog" aria-labelledby={`delete-${s.name}`} className="space-y-2 rounded-md border border-line p-2">
          <p id={`delete-${s.name}`} className="text-sm">
            Delete <span className="font-mono">{s.name}</span>? Its file is deleted from the work repo and it makes no more runs. The tickets it made stay.
          </p>
          <div className="flex gap-2">
            <button type="button" className={cn("btn", "btn-danger")} disabled={!!busy} onClick={() => void run("delete")}>
              {busy === "delete" ? "Deleting…" : "Delete it"}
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

/** One run: its ticket, state and, once finished, why. It opens the ticket's conversation. */
function Run({ r }: { r: ScheduleRun }) {
  return (
    <li className="space-y-0.5 border-b border-line px-3 py-2 text-sm">
      <div className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1">
        <AppLink to={`/messages/${encodeURIComponent(r.ticket)}`} className="min-w-0 [overflow-wrap:anywhere]">
          <span className="font-mono font-semibold">{r.ticket}</span>
          {r.title && <span className="ml-2">{r.title}</span>}
        </AppLink>
        <span className="chip">{r.state}</span>
      </div>
      {r.reason && <p className="text-xs text-muted [overflow-wrap:anywhere]">{r.reason}</p>}
    </li>
  );
}

/**
 * A schedule as a document (docs/design/schedules.md), laid out as a draft's page is: title, facts, actions, the template, then
 * the runs it made, newest first. Edit turns the page into the form, in place.
 */
export function SchedulePage({ name, state, choices }: { name: string; state: Loaded<Schedule[]>; choices?: TicketList["choices"] }) {
  const [editing, setEditing] = useState(() => typeof location !== "undefined" && new URLSearchParams(location.search).has("edit"));
  const s = state.data?.find((x) => x.name === name);
  const back = (
    <AppLink to="/tickets" className="text-sm">
      ← Tickets
    </AppLink>
  );
  if (!s) {
    return (
      <section aria-label="Schedule" className="max-w-prose space-y-3">
        {back}
        <p className="text-muted">{state.loading && !state.data ? "Loading…" : "No such schedule."}</p>
      </section>
    );
  }
  if (editing && !s.error) {
    const stop = () => {
      setEditing(false);
      if (location.search) history.replaceState(null, "", location.pathname);
    };
    return (
      <section aria-label="Schedule" className="max-w-prose space-y-3">
        {back}
        <TicketForm choices={choices} schedule={{ existing: s }} done={stop} cancel={stop} />
      </section>
    );
  }
  const runs = s.runs ?? [];
  return (
    <section aria-label="Schedule" className="max-w-prose min-w-0 space-y-3">
      {back}
      <header className="space-y-1">
        <h2 className="text-xl font-semibold [overflow-wrap:anywhere]">{s.title || s.name}</h2>
        <p className="flex flex-wrap items-center gap-x-2 gap-y-1 text-sm text-muted">
          <span className="font-mono">{s.name}</span>
          {s.role && <span className="chip">{s.role}</span>}
          {s.paused && <span className="chip">paused</span>}
        </p>
        {s.error ? (
          <p role="status" className="text-sm text-refused [overflow-wrap:anywhere]">
            ✕ Its file isn't valid, so it makes no runs: {s.error}
          </p>
        ) : (
          <p className="flex flex-wrap items-center gap-x-3 gap-y-1 text-sm text-muted" aria-label="Facts">
            <span>{when(s)}</span>
            <span>zone {s.tz}</span>
            <span>runs are made {s.state}</span>
            <span>followed by {s.followed_by ?? "no one"}</span>
            {s.repo && <span>repo <span className="font-mono">{s.repo}</span></span>}
            <span>{s.paused ? "paused" : s.next ? <>next run <Moment at={s.next} utc /></> : "no next run"}</span>
          </p>
        )}
      </header>
      <ScheduleActions s={s} edit={() => setEditing(true)} />
      {!s.error && (
        <div aria-label="The template">
          <Markdown text={s.text ?? ""} />
        </div>
      )}
      <section aria-labelledby="runs-h" className="min-w-0 space-y-1">
        <h3 id="runs-h" className="text-sm font-semibold text-muted">
          Its runs <span className="font-normal">({runs.length})</span>
        </h3>
        {runs.length === 0 ? (
          <p className="text-sm text-muted">No runs yet.</p>
        ) : (
          <ul aria-labelledby="runs-h">
            {runs.map((r) => (
              <Run key={r.ticket} r={r} />
            ))}
          </ul>
        )}
      </section>
    </section>
  );
}
