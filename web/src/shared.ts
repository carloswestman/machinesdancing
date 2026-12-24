// One event stream per browser and instance. The tabs of a browser that show one instance share a
// connection: the tab that holds the Web Lock `lockName(url)` follows the stream and posts each event on a BroadcastChannel; the others read
// it from there. A browser lets a server have 6 HTTP/1.1 connections at once, and a stream held
// open by every tab starves the fetches of the later ones.
//
// When the holder goes (the lock is released when its tab closes or crashes), another tab gets the
// lock and follows from the last event id it saw: nothing is lost, nothing is shown twice. A tab
// that opens later asks the holder (`hello`) for what it has had, so it starts as a tab that
// followed from the beginning would.
import { follow, type SseEvent, type StreamHandlers } from "./sse.ts";

const LOCK = "machinesdancing-stream";

/**
 * The name of the lock, and of the BroadcastChannel, of a stream: it includes the stream's address,
 * `/api/i/<name>/stream`, so it includes the instance. Two tabs on two instances each follow their
 * own stream, and neither sees the other's events.
 */
export const lockName = (url: string): string => `${LOCK}:${url}`;
/** The most events a tab keeps for a tab that opens later. */
const KEEP = 20_000;
/** How long a new tab waits for the holder's backlog before taking what comes. */
const BACKLOG_WAIT_MS = 1500;

type Conn = { up: boolean; why?: string };
type Msg =
  | { t: "hello"; from: string }
  | { t: "backlog"; to: string; events: SseEvent[]; conn?: Conn }
  | { t: "event"; e: SseEvent }
  | { t: "conn"; c: Conn };

export interface Env {
  locks?: LockManager;
  channel?: (name: string) => BroadcastChannel;
  follow: typeof follow;
}

const browserEnv = (): Env => ({
  locks: typeof navigator !== "undefined" ? navigator.locks : undefined,
  channel: typeof BroadcastChannel !== "undefined" ? (n) => new BroadcastChannel(n) : undefined,
  follow,
});

/** Follows `url` as `follow` does, sharing the connection with the other tabs; returns a stop. */
export function followShared(url: string, h: StreamHandlers, env: Env = browserEnv()): () => void {
  if (!env.locks || !env.channel) return env.follow(url, h);
  const id = Math.random().toString(36).slice(2);
  const name = lockName(url);
  const chan = env.channel(name);
  const abort = new AbortController();
  let holder = false;
  let stopped = false;
  let ready = false;
  let queued: Msg[] = [];
  let conn: Conn | undefined;
  let lastId: string | undefined;
  const kept: SseEvent[] = [];
  const seen = new Set<string>();
  const send = (m: Msg) => {
    try {
      chan.postMessage(m);
    } catch {
      // closed
    }
  };
  const deliver = (e: SseEvent): boolean => {
    if (e.id !== undefined) {
      if (seen.has(e.id)) return false;
      seen.add(e.id);
      lastId = e.id;
    }
    kept.push(e);
    if (kept.length > KEEP) {
      const old = kept.splice(0, kept.length - KEEP);
      for (const o of old) if (o.id !== undefined) seen.delete(o.id);
    }
    h.onEvent(e);
    return true;
  };
  const setConn = (c: Conn) => {
    conn = c;
    h.onConnection(c.up, c.why);
  };
  const handle = (m: Msg) => {
    if (m.t === "event") deliver(m.e);
    else if (m.t === "conn") setConn(m.c);
  };
  const open = () => {
    if (ready) return;
    ready = true;
    const q = queued;
    queued = [];
    for (const m of q) handle(m);
  };
  const timer = setTimeout(open, BACKLOG_WAIT_MS);
  chan.onmessage = (ev: MessageEvent<Msg>) => {
    const m = ev.data;
    if (stopped || !m) return;
    if (m.t === "hello") {
      if (holder) send({ t: "backlog", to: m.from, events: kept.slice(), conn });
    } else if (m.t === "backlog") {
      if (m.to !== id || ready || holder) return;
      for (const e of m.events) deliver(e);
      if (m.conn) setConn(m.conn);
      clearTimeout(timer);
      open();
    } else if (!holder) {
      if (ready) handle(m);
      else queued.push(m);
    }
  };
  send({ t: "hello", from: id });
  env.locks
    .request(name, { signal: abort.signal }, () => {
      if (stopped) return;
      holder = true;
      clearTimeout(timer);
      open();
      return new Promise<void>((release) => {
        const stop = env.follow(
          url,
          {
            onConnection: (up, why) => {
              const c = { up, why };
              setConn(c);
              send({ t: "conn", c });
            },
            onEvent: (e) => {
              if (deliver(e)) send({ t: "event", e });
            },
          },
          undefined,
          lastId,
        );
        abort.signal.addEventListener("abort", () => {
          stop();
          release();
        });
      });
    })
    .catch(() => {});
  return () => {
    stopped = true;
    clearTimeout(timer);
    abort.abort();
    chan.close();
  };
}
