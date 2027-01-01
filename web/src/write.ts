// The two writes. Each carries a session token from `GET /api/session`, kept in memory only (no
// cookie, no storage); one that's refused as expired is fetched again, once.

import { ApiError } from "./model.ts";
import { apiPath } from "./instance.ts";

export type Fetch = (input: string, init?: RequestInit) => Promise<Response>;

async function failure(r: Response): Promise<ApiError> {
  let b: { error?: string; tool?: string; available?: boolean } = {};
  try {
    b = (await r.json()) ?? {};
  } catch {
    /* not JSON: say the status */
  }
  return new ApiError(b.error ?? `HTTP ${r.status}`, b.tool, b.available ?? true);
}

export function writer(f: Fetch = (i, n) => fetch(i, n)) {
  let token: Promise<string> | undefined;
  const fresh = (): Promise<string> => {
    const p = (async () => {
      let r: Response;
      try {
        r = await f("/api/session", { headers: { Accept: "application/json" }, cache: "no-store" });
      } catch {
        throw new ApiError("the web app itself can't be reached", "webapp", false);
      }
      if (!r.ok) throw await failure(r);
      const t = ((await r.json()) as { token?: unknown }).token;
      if (typeof t !== "string" || !t) throw new ApiError("the web app gave no session token", "webapp", false);
      return t;
    })();
    token = p;
    // A failed fetch isn't kept: the next write asks again.
    p.catch(() => {
      if (token === p) token = undefined;
    });
    return p;
  };
  const once = async (path: string, body: unknown, t: string): Promise<Response> => {
    try {
      return await f(path, {
        method: "POST",
        headers: { "Content-Type": "application/json", Accept: "application/json", "X-CSRF-Token": t },
        body: JSON.stringify(body),
        cache: "no-store",
      });
    } catch {
      throw new ApiError("the web app itself can't be reached", "webapp", false);
    }
  };
  return async function post<T>(path: string, body: unknown): Promise<T> {
    let r = await once(path, body, await (token ?? fresh()));
    // A 403 may be a token that expired or died with a restart: one new token, one more try.
    if (r.status === 403) {
      const err = await failure(r.clone());
      if (/session token/.test(err.message)) {
        token = undefined;
        r = await once(path, body, await fresh());
      }
    }
    if (!r.ok) throw await failure(r);
    return (await r.json()) as T;
  };
}

const post = writer();

export const answer = (ticket: string, question: string, text: string) => post<{ id: string }>(apiPath("/answer"), { ticket, question, text });
export const note = (ticket: string, text: string, to?: string) => post<{ id: string }>(apiPath("/note"), to ? { ticket, text, to } : { ticket, text });
/** A post to a room, as the human; mime says which types the human may post there. */
export const roomPost = (room: string, b: { type: string; text: string; re?: string; refs?: string[] }) =>
  post<{ id: string }>(apiPath(`/rooms/${encodeURIComponent(room)}/messages`), b);
/** Posts a proposed review of `ticket`'s pull request on GitHub, through regisseur: the text and verdict as the human has them. Rejects with regisseur's reason. */
export const postReview = (ticket: string, proposal: string, verdict: string, text: string) =>
  post<{ ticket: string; proposal: string; verdict: string }>(apiPath(`/tickets/${encodeURIComponent(ticket)}/post-review`), { proposal, verdict, text });
/** Sets a proposal (a proposed review or ticket) aside, through regisseur; it stays in the thread. Rejects with regisseur's reason: a question isn't dismissed. */
export const dismiss = (ticket: string, message: string) => post<{ ticket: string; message: string }>(apiPath(`/tickets/${encodeURIComponent(ticket)}/dismiss`), { message });
export const stop = (ticket: string) => post<{ ticket: string; state: string }>(apiPath("/stop"), { ticket });

export interface TicketBody {
  id: string;
  title: string;
  text: string;
  repo?: string;
  role?: string;
  state: "draft" | "queued";
}

export const writeTicket = (b: TicketBody) => post<{ ticket: string; state: string }>(apiPath("/tickets"), b);
export const queueTicket = (id: string) => post<{ ticket: string; state: string }>(apiPath(`/tickets/${encodeURIComponent(id)}/queue`), {});
/** The human attaches a lead ticket's running agent to a ticket's room (`follow`), or detaches it (`unfollow`); regisseur refuses what the design says. */
export const followTicket = (id: string, lead: string) => post<{ ticket: string; lead: string }>(apiPath(`/tickets/${encodeURIComponent(id)}/follow`), { lead });
export const unfollowTicket = (id: string, lead: string) => post<{ ticket: string; lead: string }>(apiPath(`/tickets/${encodeURIComponent(id)}/unfollow`), { lead });
export const discardTicket = (id: string) => post<{ ticket: string; state: string }>(apiPath(`/tickets/${encodeURIComponent(id)}/discard`), {});

export interface ScheduleWrite {
  name: string;
  title: string;
  text: string;
  repo?: string;
  role?: string;
  cron: string;
  tz: string;
  state: string;
  followed_by?: string;
}

/** Said after a schedule is written, so the views of schedules read again without waiting for the stream. */
export const SCHEDULES_CHANGED = "schedules-changed";
const changed = <T,>(r: T): T => {
  if (typeof window !== "undefined") window.dispatchEvent(new Event(SCHEDULES_CHANGED));
  return r;
};

/** A new schedule, or all of an old one (a pause stays as it was). regisseur checks it and says why it refuses. */
export const writeSchedule = (b: ScheduleWrite) => post<{ schedule: string }>(apiPath("/schedules"), b).then(changed);
const change = (name: string, op: "pause" | "resume" | "delete") => post<{ schedule: string }>(apiPath(`/schedules/${encodeURIComponent(name)}/${op}`), {}).then(changed);
export const pauseSchedule = (name: string) => change(name, "pause");
export const resumeSchedule = (name: string) => change(name, "resume");
export const deleteSchedule = (name: string) => change(name, "delete");
