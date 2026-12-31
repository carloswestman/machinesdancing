import { useId, useState } from "react";
import { ApiError, type Ticket, type TicketList } from "../model.ts";
import { followChoices, followedBy, followingNow } from "../follow.ts";
import * as write from "../write.ts";
import { WriteError } from "./Actions.tsx";
import { go, pageHref } from "../route.ts";

const toError = (e: unknown): ApiError => (e instanceof ApiError ? e : new ApiError(e instanceof Error ? e.message : String(e)));

/**
 * In the conversation's header, beside who is in the room: the leads following this ticket, each with a way to
 * stop, and "Follow with" the running leads to attach. Nothing when there is no one to attach and no one following.
 */
export function Follow({ ticket, tickets, choices, follow = write.followTicket, unfollow = write.unfollowTicket }: { ticket: Ticket; tickets: Ticket[]; choices?: TicketList["choices"]; follow?: typeof write.followTicket; unfollow?: typeof write.unfollowTicket }) {
  const pick = useId();
  const [lead, setLead] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<ApiError>();
  const options = followChoices(tickets, ticket, choices);
  const now = followingNow(tickets, ticket, choices);
  if (options.length === 0 && now.length === 0) return null;
  const which = options.some((o) => o.ticket === lead) ? lead : options[0]?.ticket;
  const run = async (f: () => Promise<unknown>) => {
    setBusy(true);
    setError(undefined);
    try {
      await f();
    } catch (e) {
      setError(toError(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="space-y-1 text-sm" aria-label="Followers">
      {now.length > 0 && (
        <ul className="flex flex-wrap items-center gap-x-3 gap-y-1">
          {now.map((f) => (
            <li key={f.lead} className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1">
              <span className="whitespace-nowrap text-muted">Followed by</span>
              <a
                href={pageHref(`/messages/${encodeURIComponent(f.lead)}`)}
                className="min-w-0 [overflow-wrap:anywhere]"
                onClick={(e) => {
                  if (e.metaKey || e.ctrlKey || e.shiftKey || e.button !== 0) return;
                  e.preventDefault();
                  go(`/messages/${encodeURIComponent(f.lead)}`);
                }}
              >
                {f.title}
              </a>
              {f.ended && <span className="chip">ended</span>}
              <button type="button" className="btn" disabled={busy} aria-label={`Stop following with ${f.title}`} onClick={() => void run(() => unfollow(ticket.ticket, f.lead))}>
                Stop following
              </button>
            </li>
          ))}
        </ul>
      )}
      {which && (
        <div className="flex flex-wrap items-center gap-2">
          <label htmlFor={pick} className="text-muted">
            Follow with
          </label>
          <select id={pick} className="min-w-0 max-w-full rounded-md border border-line bg-raised p-1" value={which} onChange={(e) => setLead(e.target.value)}>
            {options.map((o) => (
              <option key={o.ticket} value={o.ticket}>
                {o.title || o.ticket}
              </option>
            ))}
          </select>
          <button type="button" className="btn" disabled={busy} onClick={() => void run(() => follow(ticket.ticket, which))}>
            Follow
          </button>
        </div>
      )}
      {error && <WriteError error={error} />}
    </div>
  );
}

/** In a lead's facts, beside the tickets it proposed: the tickets it follows, each a link to its conversation. */
export function LeadFollows({ ticket, tickets }: { ticket: Ticket; tickets: Ticket[] }) {
  const h = useId();
  const items = followedBy(tickets, ticket);
  return (
    <section aria-labelledby={h} className="min-w-0 space-y-2">
      <h3 id={h} className="text-lg font-semibold">
        Tickets it follows
      </h3>
      {items.length === 0 ? (
        <p className="text-sm text-muted">None. Use Follow with, in a ticket's conversation, to attach it.</p>
      ) : (
        <ul className="space-y-2">
          {items.map((t) => (
            <li key={t.ticket} className="panel min-w-0 p-3 text-sm [overflow-wrap:anywhere]">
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
