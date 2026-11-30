import { useCallback, useEffect, useRef, useState } from "react";
import * as api from "./api.ts";
import { ApiError, feedItem, mergeMessages, type FeedItem, type Message, type Source, type Ticket, type TicketEvent, type TicketList, type ToolState } from "./model.ts";
import { follow, type StreamHandlers } from "./sse.ts";
import { parseReplay, playReplay, type ReplayConfig } from "./replay.ts";
import type { Metrics, Range } from "./metrics.ts";

export interface Loaded<T> {
  data?: T;
  error?: ApiError;
  loading: boolean;
}

const FEED_MAX = 300;

export interface Live {
  /** Whether this browser has the stream. */
  connected: boolean;
  why?: string;
  tools: Record<Source, ToolState>;
  feed: FeedItem[];
  /** Bumps whenever something arrives, per source: views refetch on it. */
  ticks: Record<Source, number>;
  /** mime lines as they arrive, for the open conversation. */
  mime: Message[];
  /** Set when the page is a replay: what it plays, and what to say about it. A live stream isn't opened then. */
  replay?: { config: ReplayConfig; note?: string } | { error: string };
}

/** The live stream: reconnects with Last-Event-ID, says which tool is down. */
export function useLive(): Live {
  const [replay] = useState(() => parseReplay(location.search));
  const [note, setNote] = useState<string | undefined>();
  const [live, setLive] = useState<Live>({
    connected: false,
    tools: { regisseur: { available: true }, mime: { available: true } },
    feed: [],
    ticks: { regisseur: 0, mime: 0 },
    mime: [],
  });
  useEffect(() => {
    const handlers: StreamHandlers = {
      onConnection: (up, why) => setLive((l) => ({ ...l, connected: up, why: up ? undefined : why })),
      onEvent: (e) => {
        let data: { source?: Source; available?: boolean; error?: string | null; id?: string | null; event?: Record<string, unknown> };
        try {
          data = JSON.parse(e.data);
        } catch {
          return;
        }
        if (e.event === "status" && (data.source === "regisseur" || data.source === "mime")) {
          const source = data.source;
          setLive((l) => ({ ...l, tools: { ...l.tools, [source]: { available: !!data.available, error: data.error } } }));
        } else if ((e.event === "regisseur" || e.event === "mime") && data.event) {
          const source = e.event;
          const item = feedItem(source, data.id ?? null, data.event);
          setLive((l) => ({
            ...l,
            feed: [item, ...l.feed].slice(0, FEED_MAX),
            ticks: { ...l.ticks, [source]: l.ticks[source] + 1 },
            mime: source === "mime" ? [...l.mime, data.event as unknown as Message].slice(-FEED_MAX) : l.mime,
          }));
        }
      },
    };
    if (replay === null) return follow("/api/stream", handlers);
    if ("error" in replay) {
      handlers.onConnection(false, replay.error);
      return;
    }
    return playReplay(replay, { ...handlers, onNote: setNote });
  }, [replay]);
  return { ...live, replay: replay === null ? undefined : "error" in replay ? replay : { config: replay, note } };
}

/** Fetches again when `tick` changes (debounced) and on a slow timer, so a missed event heals. */
function useFetched<T>(load: (s: AbortSignal) => Promise<T>, tick: number, key: string): Loaded<T> {
  const [state, setState] = useState<Loaded<T>>({ loading: true });
  const loadRef = useRef(load);
  loadRef.current = load;
  const run = useCallback(
    (signal: AbortSignal) => {
      loadRef.current(signal).then(
        (data) => setState({ data, loading: false }),
        (e) => {
          if (signal.aborted) return;
          // Keep what was shown: a tool that's down doesn't blank the page.
          setState((s) => ({ data: s.data, error: e instanceof ApiError ? e : new ApiError(String(e)), loading: false }));
        },
      );
    },
    [],
  );
  useEffect(() => {
    const abort = new AbortController();
    setState((s) => (s.data && s.error === undefined ? s : { loading: true }));
    const t = setTimeout(() => run(abort.signal), tick === 0 ? 0 : 400);
    const poll = setInterval(() => run(abort.signal), 15_000);
    return () => {
      abort.abort();
      clearTimeout(t);
      clearInterval(poll);
    };
  }, [tick, key, run]);
  return state;
}

export function useTickets(tick: number): Loaded<TicketList> {
  return useFetched((s) => api.tickets(s), tick, "tickets");
}

/** The dashboard's numbers for a range; they are computed once on the server, so asking is cheap. */
export function useMetrics(range: Range): Loaded<Metrics> {
  return useFetched((s) => api.metrics(range, s), 0, `metrics-${range}`);
}

export function useTicket(id: string, tick: number): Loaded<{ ticket: Ticket }> {
  return useFetched((s) => api.ticket(id, s), tick, id);
}

/** The ticket's timeline; fetched again as regisseur's events arrive on the stream. */
export function useEvents(id: string, tick: number): Loaded<{ events: TicketEvent[]; truncated?: boolean }> {
  return useFetched((s) => api.events(id, s), tick, `events-${id}`);
}

export function useMessages(id: string, tick: number): Loaded<Message[]> & { complete?: boolean } {
  const [seen, setSeen] = useState<{ id: string; list: Message[] }>({ id, list: [] });
  const r = useFetched((s) => api.messages(id, s), tick, id);
  const list = r.data ? mergeMessages(seen.id === id ? seen.list : [], r.data.messages) : [];
  useEffect(() => {
    if (r.data) setSeen({ id, list });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [r.data]);
  return { data: r.data ? list : seen.id === id && seen.list.length ? seen.list : undefined, error: r.error, loading: r.loading, complete: r.data?.complete };
}

/** The time, as milliseconds, renewed every `every` ms: for how long something has waited. */
export function useNow(every: number): number {
  const [now, setNow] = useState(Date.now());
  useEffect(() => {
    const t = setInterval(() => setNow(Date.now()), every);
    return () => clearInterval(t);
  }, [every]);
  return now;
}
