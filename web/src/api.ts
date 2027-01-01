import { ApiError, type Message, type TicketEvent, type Ticket, type TicketList } from "./model.ts";
import type { Metrics, Range } from "./metrics.ts";
import { apiPath } from "./instance.ts";

async function getJson<T>(path: string, signal?: AbortSignal): Promise<T> {
  let r: Response;
  try {
    r = await fetch(path, { headers: { Accept: "application/json" }, cache: "no-store", signal });
  } catch (e) {
    if (signal?.aborted) throw e;
    throw new ApiError("the web app itself can't be reached", "webapp", false);
  }
  let body: unknown;
  try {
    body = await r.json();
  } catch {
    throw new ApiError(`HTTP ${r.status}`, undefined, r.ok);
  }
  if (!r.ok) {
    const b = (body ?? {}) as { error?: string; tool?: string; available?: boolean };
    throw new ApiError(b.error ?? `HTTP ${r.status}`, b.tool, b.available ?? true);
  }
  return body as T;
}

/** The instances of the host, in the order the picker lists them. */
export const instances = (s?: AbortSignal) => getJson<{ instances: string[] }>("/api/instances", s);

/** The tickets of the instance being shown (see instance.ts); each knows its work repo, which regisseur says once for the list. */
export const tickets = async (s?: AbortSignal) => {
  const list = await getJson<TicketList>(apiPath("/tickets?finished=20"), s);
  return { ...list, tickets: list.tickets.map((t) => ({ ...t, work: list.work })) };
};
/** Another instance's tickets, whichever instance is on screen: the picker only counts them. */
export const ticketsOf = (name: string, s?: AbortSignal) => getJson<TicketList>(`/api/i/${encodeURIComponent(name)}/tickets`, s);
export const ticket = async (id: string, s?: AbortSignal) => {
  const r = await getJson<{ ticket: Ticket; work?: string }>(apiPath(`/tickets/${encodeURIComponent(id)}`), s);
  return { ...r, ticket: { ...r.ticket, work: r.work } };
};
export const messages = (id: string, s?: AbortSignal) =>
  getJson<{ messages: Message[]; complete: boolean }>(apiPath(`/tickets/${encodeURIComponent(id)}/messages`), s);
export const events = (id: string, s?: AbortSignal) =>
  getJson<{ events: TicketEvent[]; truncated?: boolean }>(apiPath(`/tickets/${encodeURIComponent(id)}/events`), s);

export const types = (s?: AbortSignal) => getJson<{ types: import("./fields.ts").Schemas }>(apiPath("/types"), s);

export const metrics = (range: Range, s?: AbortSignal) => getJson<Metrics>(apiPath(`/metrics?range=${range}`), s);
/** barre's last lines, of one VM or all. */
export const egress = (vm: string | undefined, s?: AbortSignal) =>
  getJson<{ lines: import("./graph.ts").BarreLine[] }>(apiPath(`/egress?${vm ? `vm=${encodeURIComponent(vm)}&` : ""}n=5000`), s);
/** barre's record of a window counted by endpoint and bucket, for a window with too many lines to send. */
export const egressCounts = (vm: string | undefined, since: number, until: number, bucket: number, s?: AbortSignal) =>
  getJson<import("./endpoints.ts").Counted>(apiPath(`/egress?${vm ? `vm=${encodeURIComponent(vm)}&` : ""}since=${since}&until=${until}&bucket=${bucket}`), s);

/** The configuration the instance's regisseur runs (see instanceView.ts). */
export const instance = (s?: AbortSignal) => getJson<import("./instanceView.ts").InstanceInfo>(apiPath("/instance"), s);

/** The instance's rooms, each with the human's rights, when it last moved and what it waits on the human for. */
export const rooms = (s?: AbortSignal) => getJson<{ rooms: import("./rooms.ts").Room[] }>(apiPath("/rooms"), s);
/** A room's posts, oldest first. */
export const roomMessages = (name: string, s?: AbortSignal) =>
  getJson<{ messages: Message[]; complete: boolean }>(apiPath(`/rooms/${encodeURIComponent(name)}/messages`), s);

/** The instance's schedules: their fields, template, next run and the tickets they made. */
export const schedules = (s?: AbortSignal) => getJson<{ schedules: import("./schedules.ts").Schedule[] }>(apiPath("/schedules"), s);
