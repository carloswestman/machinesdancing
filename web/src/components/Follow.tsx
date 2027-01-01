import { useId, useState } from "react";
import { ApiError, type Ticket, type TicketList } from "../model.ts";
import { followChoices, followedBy, followingNow, shortName } from "../follow.ts";
import * as write from "../write.ts";
import { WriteError } from "./Actions.tsx";
import { go, pageHref } from "../route.ts";

const toError = (e: unknown): ApiError => (e instanceof ApiError ? e : new ApiError(e instanceof Error ? e.message : String(e)));

/**
 * At the end of the conversation's members line: each lead following this ticket, by short name with a ×
 * to stop, and a small "+ lead" to attach a running one (at once with one, from a short menu with several).
 * Nothing when there is no one to attach and no one following.
 */
export function Follow({ ticket, tickets, choices, follow = write.followTicket, unfollow = write.unfollowTicket }: { ticket: Ticket; tickets: Ticket[]; choices?: TicketList["choices"]; follow?: typeof write.followTicket; unfollow?: typeof write.unfollowTicket }) {
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<ApiError>();
  const options = followChoices(tickets, ticket, choices);
  const now = followingNow(tickets, ticket, choices);
  if (options.length === 0 && now.length === 0) return null;
  const run = async (f: () => Promise<unknown>) => {
    setBusy(true);
    setError(undefined);
    setOpen(false);
    try {
      await f();
    } catch (e) {
      setError(toError(e));
    } finally {
      setBusy(false);
    }
  };
  const small = "rounded border border-line px-1.5 text-xs leading-5 hover:bg-raised disabled:opacity-50";
  return (
    <>
      {now.map((f) => (
        <span key={f.lead} className="inline-flex items-center gap-1 whitespace-nowrap" aria-label={`Followed by ${f.title}`}>
          <a
            href={pageHref(`/messages/${encodeURIComponent(f.lead)}`)}
            title={f.title}
            onClick={(e) => {
              if (e.metaKey || e.ctrlKey || e.shiftKey || e.button !== 0) return;
              e.preventDefault();
              go(`/messages/${encodeURIComponent(f.lead)}`);
            }}
          >
            {shortName(f.title, f.lead)}
          </a>
          {f.ended && <span className="chip">ended</span>}
          <button type="button" className={small} disabled={busy} title={`Stop following with ${f.title}`} aria-label={`Stop following with ${f.title}`} onClick={() => void run(() => unfollow(ticket.ticket, f.lead))}>
            ×
          </button>
        </span>
      ))}
      {options.length === 1 && (
        <button type="button" className={small} disabled={busy} title={`Follow with ${options[0].title || options[0].ticket}`} onClick={() => void run(() => follow(ticket.ticket, options[0].ticket))}>
          + {shortName(options[0].title, options[0].ticket)}
        </button>
      )}
      {options.length > 1 && (
        <span className="relative inline-block">
          <button type="button" className={small} disabled={busy} aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen(!open)}>
            + lead
          </button>
          {open && (
            <ul role="menu" className="absolute left-0 top-full z-10 mt-1 min-w-max rounded-md border border-line bg-raised py-1 text-sm shadow">
              {options.map((o) => (
                <li key={o.ticket} role="none">
                  <button type="button" role="menuitem" className="block w-full px-3 py-1 text-left hover:bg-line" title={o.title || o.ticket} onClick={() => void run(() => follow(ticket.ticket, o.ticket))}>
                    {shortName(o.title, o.ticket)}
                  </button>
                </li>
              ))}
            </ul>
          )}
        </span>
      )}
      {error && <WriteError error={error} />}
    </>
  );
}

/** In a lead's facts, beside the tickets it proposed: the tickets it follows, each a link to its conversation. */
export function LeadFollows({ ticket, tickets }: { ticket: Ticket; tickets: Ticket[] }) {
  const h = useId();
  const items = followedBy(tickets, ticket);
  return (
    <section aria-labelledby={h} className="panel min-w-0 space-y-2 p-3">
      <h3 id={h} className="text-lg font-semibold">
        Tickets it follows
      </h3>
      {items.length === 0 ? (
        <p className="text-sm text-muted">None. Use + lead, in the members line of a ticket's conversation, to attach it.</p>
      ) : (
        <ul className="space-y-3">
          {items.map((t) => (
            <li key={t.ticket} className="min-w-0 text-sm [overflow-wrap:anywhere]">
              <div className="flex flex-wrap items-start justify-between gap-2">
                <a
                  href={pageHref(`/messages/${encodeURIComponent(t.ticket)}`)}
                  onClick={(e) => {
                    if (e.metaKey || e.ctrlKey || e.shiftKey || e.button !== 0) return;
                    e.preventDefault();
                    go(`/messages/${encodeURIComponent(t.ticket)}`);
                  }}
                >
                  {t.title}
                </a>
                {t.state && <span className="chip">{t.state}</span>}
              </div>
              <p className="font-mono text-xs text-muted">{t.ticket}</p>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
