import { ApiError, type Message, type TicketEvent, type Ticket, type TicketList } from "./model.ts";
import type { Metrics, Range } from "./metrics.ts";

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

export const tickets = (s?: AbortSignal) => getJson<TicketList>("/api/tickets?finished=20", s);
export const ticket = (id: string, s?: AbortSignal) => getJson<{ ticket: Ticket }>(`/api/tickets/${encodeURIComponent(id)}`, s);
export const messages = (id: string, s?: AbortSignal) =>
  getJson<{ messages: Message[]; complete: boolean }>(`/api/tickets/${encodeURIComponent(id)}/messages`, s);
export const events = (id: string, s?: AbortSignal) =>
  getJson<{ events: TicketEvent[]; truncated?: boolean }>(`/api/tickets/${encodeURIComponent(id)}/events`, s);

export const types = (s?: AbortSignal) => getJson<{ types: import("./fields.ts").Schemas }>("/api/types", s);

export const metrics = (range: Range, s?: AbortSignal) => getJson<Metrics>(`/api/metrics?range=${range}`, s);
/** barre's last lines, of one VM or all. */
export const egress = (vm: string | undefined, s?: AbortSignal) =>
  getJson<{ lines: import("./graph.ts").BarreLine[] }>(`/api/egress?${vm ? `vm=${encodeURIComponent(vm)}&` : ""}n=5000`, s);
/** barre's record of a window counted by endpoint and bucket, for a window with too many lines to send. */
export const egressCounts = (vm: string | undefined, since: number, until: number, bucket: number, s?: AbortSignal) =>
  getJson<import("./endpoints.ts").Counted>(`/api/egress?${vm ? `vm=${encodeURIComponent(vm)}&` : ""}since=${since}&until=${until}&bucket=${bucket}`, s);
