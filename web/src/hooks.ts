import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import * as api from "./api.ts";
import { ApiError, pickerCounts, mergeMessages, type Message, type Source, type Ticket, type TicketEvent, type TicketList, type ToolState } from "./model.ts";
import { type StreamHandlers } from "./sse.ts";
import { followShared } from "./shared.ts";
import { apiPath } from "./instance.ts";
import { load, parseReplay, playReplay, type ReplayConfig, type ReplayLine } from "./replay.ts";
import { saveSpeed, readSpeed } from "./controls.ts";
import { Travel, type Mark, type Speed, type TravelState, type View } from "./timebar.ts";
import type { Presence } from "./trend.ts";
import type { Counted } from "./endpoints.ts";
import type { Room } from "./rooms.ts";
import { GraphStore, type BarreLine } from "./graph.ts";
import type { Metrics, Range } from "./metrics.ts";

export interface Loaded<T> {
  data?: T;
  error?: ApiError;
  loading: boolean;
}

/** The mime lines kept for the open conversation. */
const FEED_MAX = 300;

export interface TimeApi {
  state: TravelState;
  marks: Mark[];
  /** How many agents there were, minute by minute, over the bar's window. */
  trend?: Presence;
  seek(at: number, play?: boolean): void;
  scrub(at: number): void;
  play(): void;
  pause(): void;
  setSpeed(s: Speed): void;
  goLive(): void;
  setView(v: View): void;
}

export interface Live {
  /** Whether this browser has the stream. */
  connected: boolean;
  why?: string;
  tools: Record<Source, ToolState>;
  /** Bumps whenever something arrives, per source: views refetch on it. */
  ticks: Record<Source, number>;
  /** mime lines as they arrive, for the open conversation. */
  mime: Message[];
  /** The ids of the proposals regisseur posted (`review.posted`) or the human dismissed (`ask.dismissed`), as they arrive: they no longer wait. */
  posted: ReadonlySet<string>;
  /** Set when the page is a replay: what it plays, and what to say about it. A live stream isn't opened then. */
  replay?: { config: ReplayConfig; note?: string } | { error: string };
  /** The time bar: where the page is in time. Absent in a replay from the address, which has its own way. */
  time?: TimeApi;
  /** Whether the graph, its list, its panel and the feed show the past (a replay, or the bar's moment) and not the instance. */
  past: boolean;
  /** What the graph draws and its list says: fed the same lines as the feed, from the stream or the replay. */
  graph: GraphStore;
}

/** The live stream: reconnects with Last-Event-ID, says which tool is down. */
export function useLive(): Live {
  const [replay] = useState(() => parseReplay(location.search));
  const [graph] = useState(() => new GraphStore(replay !== null));
  const [note, setNote] = useState<string | undefined>();
  const [travelState, setTravelState] = useState<TravelState | undefined>();
  const [marks, setMarks] = useState<Mark[]>([]);
  const [trend, setTrend] = useState<Presence | undefined>();
  const travel = useRef<Travel | undefined>(undefined);
  const [live, setLive] = useState<Omit<Live, "graph" | "time" | "past">>({
    connected: false,
    tools: { regisseur: { available: true }, mime: { available: true } },
    ticks: { regisseur: 0, mime: 0 },
    mime: [],
    posted: new Set(),
  });
  useEffect(() => {
    // Lines arrive far faster than a page can show them (a replay at 720×, or a busy hour on
    // reconnecting): the graph takes each at once, and the React state is renewed a few times a second.
    const pending = { mime: [] as Message[], posted: [] as string[], ticks: { regisseur: 0, mime: 0 } };
    let timer: ReturnType<typeof setTimeout> | undefined;
    const flush = () => {
      timer = undefined;
      const { mime, ticks } = { mime: pending.mime, ticks: { ...pending.ticks } };
      const posted = pending.posted;
      pending.mime = [];
      pending.posted = [];
      pending.ticks = { regisseur: 0, mime: 0 };
      setLive((l) => ({
        ...l,
        posted: posted.length ? new Set([...l.posted, ...posted]) : l.posted,
        ticks: { regisseur: l.ticks.regisseur + ticks.regisseur, mime: l.ticks.mime + ticks.mime },
        mime: mime.length ? [...l.mime, ...mime].slice(-FEED_MAX) : l.mime,
      }));
    };
    const schedule = () => {
      timer ??= setTimeout(flush, 250);
    };
    // Whether the lines are the instance's (live) or a moment of the past: only live lines make views refetch.
    let past = replay !== null;
    const apply = (source: Source | "barre", id: string, event: Record<string, unknown>, feed = true) => {
      graph.apply({ source, id, event });
      if (source !== "barre") {
        if (!past) pending.ticks[source]++;
        if (source === "mime" && feed) pending.mime.push(event as unknown as Message);
        if (source === "regisseur" && !past && event.event === "review.posted" && typeof event.proposal === "string") pending.posted.push(event.proposal);
        // A dismissed proposal stops waiting as a posted one does.
        if (source === "regisseur" && !past && event.event === "ask.dismissed" && typeof event.message === "string") pending.posted.push(event.message);
      }
      schedule();
    };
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
        } else if (e.event === "barre" && data.event) {
          apply("barre", data.id ?? "", data.event);
          travel.current?.noteLive({ source: "barre", id: data.id ?? "", event: data.event });
        } else if ((e.event === "regisseur" || e.event === "mime") && data.event) {
          apply(e.event, data.id ?? "", data.event);
          travel.current?.noteLive({ source: e.event, id: data.id ?? "", event: data.event });
        }
      },
    };
    const done = () => clearTimeout(timer);
    if (replay === null) {
      const startLive = () => {
        // One stream carries the instance's regisseur's, mime's and barre's lines, and the tabs of this browser that show the instance share it.
        return followShared(apiPath("/stream"), handlers);
      };
      const t = new Travel({
        speed: readSpeed(),
        loadDay: (day, signal) => load({ day, speed: 1 }, fetch, signal),
        reset: (toPast) => {
          past = toPast;
          pending.mime = [];
          pending.posted = [];
          pending.ticks = { regisseur: 0, mime: 0 };
          setLive((l) => ({ ...l, mime: [], connected: toPast, why: undefined }));
          graph.reset(toPast);
        },
        line: (l: ReplayLine, feed) => apply(l.source, l.id, l.event, feed),
        startLive: () => {
          past = false;
          return startLive();
        },
        still: (on) => (graph.still = on),
        watch: (ms) => graph.setTime(ms),
        onState: setTravelState,
        onMarks: setMarks,
        onTrend: setTrend,
        clock: { now: () => performance.now(), setTimeout: (f, ms) => setTimeout(f, ms), clearTimeout: (x) => clearTimeout(x as number) },
        wall: () => Date.now(),
      });
      travel.current = t;
      setTravelState(t.state);
      // The marks of the last 24 hours, after the page has drawn; and again now and then, for today's.
      const first = setTimeout(() => void t.cover(), 1500);
      const again = setInterval(() => t.state.live && void t.cover(), 300_000);
      return () => {
        clearTimeout(first);
        clearInterval(again);
        t.close();
        travel.current = undefined;
        done();
      };
    }
    if ("error" in replay) {
      handlers.onConnection(false, replay.error);
      return;
    }
    const stop = playReplay(replay, { ...handlers, onNote: setNote });
    return () => {
      stop();
      done();
    };
  }, [replay, graph]);
  const time = useMemo<TimeApi | undefined>(
    () =>
      travelState && {
        state: travelState,
        marks,
        trend,
        seek: (at, play) => travel.current?.seek(at, play),
        scrub: (at) => travel.current?.scrub(at),
        play: () => travel.current?.play(),
        pause: () => travel.current?.pause(),
        setSpeed: (x) => {
          saveSpeed(x);
          travel.current?.setSpeed(x);
        },
        goLive: () => travel.current?.goLive(),
        setView: (v) => travel.current?.setView(v),
      },
    [travelState, marks, trend],
  );
  return { ...live, graph, time, past: replay !== null || (travelState !== undefined && !travelState.live), replay: replay === null ? undefined : "error" in replay ? replay : { config: replay, note } };
}

/** Fetches again when `tick` changes (debounced) and on a slow timer, so a missed event heals. */
function useFetched<T>(load: (s: AbortSignal) => Promise<T>, tick: number, key: string, poll = true): Loaded<T> {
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
    const timer = poll ? setInterval(() => run(abort.signal), 15_000) : undefined;
    return () => {
      abort.abort();
      clearTimeout(t);
      clearInterval(timer);
    };
  }, [tick, key, run, poll]);
  return state;
}

export function useTickets(tick: number): Loaded<TicketList> {
  return useFetched((s) => api.tickets(s), tick, "tickets");
}

/** The schedules; read again when regisseur's events arrive and after the human changes one. */
export function useSchedules(tick: number): Loaded<import("./schedules.ts").Schedule[]> {
  const [bump, setBump] = useState(0);
  useEffect(() => {
    const on = () => setBump((b) => b + 1);
    window.addEventListener("schedules-changed", on);
    return () => window.removeEventListener("schedules-changed", on);
  }, []);
  return useFetched((s) => api.schedules(s).then((r) => r.schedules), tick + bump, "schedules");
}

/**
 * What waits for the human in the other instances, by name: fetched once and again whenever this instance's stream ticks
 * (a tick of another's isn't heard here, so the count can be a little behind), and every 15 seconds.
 */
export function usePending(names: string[], current: string, tick: number): Record<string, number> {
  const [counts, setCounts] = useState<Record<string, number>>({});
  const others = names.filter((n) => n !== current).join("\n");
  useEffect(() => {
    if (!others) {
      setCounts({});
      return;
    }
    const abort = new AbortController();
    const run = () =>
      Promise.all(
        others.split("\n").map((n) =>
          api.ticketsOf(n, abort.signal).then(
            (l) => [n, l.tickets] as const,
            () => [n, undefined] as const,
          ),
        ),
      ).then((rows) => {
        if (!abort.signal.aborted) setCounts(pickerCounts(Object.fromEntries(rows), current));
      });
    const t = setTimeout(run, tick === 0 ? 0 : 400);
    const timer = setInterval(run, 15_000);
    return () => {
      abort.abort();
      clearTimeout(t);
      clearInterval(timer);
    };
  }, [others, current, tick]);
  return counts;
}

/** The schema of every type a channel carries, which a message is rendered from. */
export function useTypes(): Loaded<{ types: import("./fields.ts").Schemas }> {
  return useFetched((s) => api.types(s), 0, "types");
}

/** The configuration regisseur runs, and the commit it loaded; asked again on a slow timer, which is as often as it changes. */
export function useInstance(): Loaded<import("./instanceView.ts").InstanceInfo> {
  return useFetched((s) => api.instance(s), 0, "instance");
}

/** What barre counted in the last day, for the refusals beside the allow lists; asked once. */
export function useDayOfEgress(): Loaded<import("./endpoints.ts").Counted> {
  return useFetched(
    (s) => {
      const until = Date.now();
      return api.egressCounts(undefined, until - 24 * 3600_000, until, 24 * 3600_000, s);
    },
    0,
    "egress-day",
    false,
  );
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

/** The timelines of several tickets as one list (none, for no tickets), fetched again as regisseur's events arrive. */
export function useEventsOf(ids: string[], tick: number): Loaded<TicketEvent[]> {
  return useFetched(async (s) => (await Promise.all(ids.map((id) => api.events(id, s)))).flatMap((r) => r.events), tick, `events-of-${ids.join(",")}`);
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

/** The instance's rooms (none, for an instance without templates). */
export function useRooms(tick: number): Loaded<Room[]> {
  return useFetched((s) => api.rooms(s).then((x) => x.rooms), tick, "rooms");
}

/** One room's posts (none until there is a room: `name` undefined), kept as `useMessages` keeps them. */
export function useRoomMessages(name: string | undefined, tick: number): Loaded<Message[]> {
  const [seen, setSeen] = useState<{ name?: string; list: Message[] }>({ list: [] });
  const r = useFetched((s) => (name ? api.roomMessages(name, s) : Promise.resolve(undefined)), tick, `room-${name ?? ""}`);
  const list = r.data ? mergeMessages(seen.name === name ? seen.list : [], r.data.messages) : [];
  useEffect(() => {
    if (r.data) setSeen({ name, list });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [r.data]);
  return { data: r.data ? list : seen.name === name && seen.list.length ? seen.list : undefined, error: r.error, loading: r.loading };
}

/** The posts of several rooms, each with the ticket it belongs to (none, for no rooms), fetched again as mime's messages arrive. */
export function useRoomsMessages(rooms: { lead: string; room: string }[], tick: number): Loaded<{ lead: string; messages: Message[] }[]> {
  return useFetched(async (s) => Promise.all(rooms.map(async (r) => ({ lead: r.lead, messages: (await api.roomMessages(r.room, s)).messages }))), tick, `rooms-${rooms.map((r) => r.room).join(",")}`);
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

/** A number that changes (at most every `every` ms) when the graph does: what a list re-renders on. */
export function useGraphVersion(g: GraphStore, every = 250): number {
  const [v, setV] = useState(g.version);
  useEffect(() => {
    let t: ReturnType<typeof setTimeout> | undefined;
    const on = () => {
      if (t === undefined)
        t = setTimeout(() => {
          t = undefined;
          setV(g.version);
        }, every);
    };
    const off = g.onChange(on);
    return () => {
      off();
      clearTimeout(t);
    };
  }, [g, every]);
  return v;
}

/** barre's recent lines for one VM (its egress), or all (the hub), fetched again when the page hears from barre. */
export function useEgress(vm: string | undefined, tick: number, on = true): Loaded<{ lines: BarreLine[] }> {
  return useFetched((s) => (on ? api.egress(vm, s) : Promise.resolve({ lines: [] })), tick, `egress-${vm ?? "all"}-${on}`);
}

/** The record's counts of a window by endpoint, when its lines are too many to count here: fetched once for the window and bucket (the stream brings what comes after), as each read costs the record a day's lines. Off (`on` false) it fetches nothing. */
export function useEgressCounts(vm: string | undefined, since: number, until: number, bucket: number, on: boolean): Loaded<Counted> {
  return useFetched((s) => (on ? api.egressCounts(vm, since, until, bucket, s) : Promise.resolve(undefined as unknown as Counted)), 0, `counts-${vm ?? "all"}-${since}-${until}-${bucket}-${on}`, false);
}
