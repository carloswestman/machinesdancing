// Server-sent events over fetch, so that a reconnect after any failure (not
// only a dropped connection) can send `Last-Event-ID` itself: EventSource
// gives that up once the server has answered with an error.

export interface SseEvent {
  event: string;
  data: string;
  id?: string;
}

/** Splits a stream of text into events, keeping what's incomplete for the next chunk. */
export class SseParser {
  private buf = "";
  private ev = "";
  private data: string[] = [];
  private id: string | undefined;
  /** The last `id:` seen, which is what a reconnect sends. */
  lastId: string | undefined;
  /** The server's `retry:` in ms. */
  retry: number | undefined;

  push(chunk: string): SseEvent[] {
    this.buf += chunk;
    const out: SseEvent[] = [];
    let nl: number;
    while ((nl = this.buf.search(/\r\n|\n|\r/)) >= 0) {
      const m = /^(\r\n|\n|\r)/.exec(this.buf.slice(nl));
      const len = m ? m[0].length : 1;
      // A lone \r at the very end might be half of \r\n: wait for more.
      if (this.buf[nl] === "\r" && nl + 1 === this.buf.length) break;
      const line = this.buf.slice(0, nl);
      this.buf = this.buf.slice(nl + len);
      if (line === "") {
        if (this.data.length > 0 || this.ev) {
          out.push({ event: this.ev || "message", data: this.data.join("\n"), id: this.id });
          if (this.id !== undefined) this.lastId = this.id;
        }
        this.ev = "";
        this.data = [];
        this.id = undefined;
        continue;
      }
      if (line.startsWith(":")) continue;
      const i = line.indexOf(":");
      const field = i < 0 ? line : line.slice(0, i);
      let value = i < 0 ? "" : line.slice(i + 1);
      if (value.startsWith(" ")) value = value.slice(1);
      if (field === "event") this.ev = value;
      else if (field === "data") this.data.push(value);
      else if (field === "id" && !value.includes("\0")) this.id = value;
      else if (field === "retry" && /^\d+$/.test(value)) this.retry = Number(value);
    }
    return out;
  }
}

export interface StreamHandlers {
  onEvent(e: SseEvent): void;
  /** The connection: true when the server has answered, false when it's gone. */
  onConnection(up: boolean, why?: string): void;
}

/** Backoff for the nth failure in a row, in ms: 1 s doubling to 30 s. */
export function backoff(failures: number, retry = 1000): number {
  return Math.min(30_000, retry * 2 ** Math.max(0, failures - 1));
}

/**
 * Follows `url` for good: when the connection fails or ends, waits and asks
 * again with `Last-Event-ID` set to the last id received. Returns a stop.
 */
export function follow(url: string, h: StreamHandlers, fetchFn: typeof fetch = fetch, lastId?: string): () => void {
  const abort = new AbortController();
  const parser = new SseParser();
  parser.lastId = lastId;
  let failures = 0;
  (async () => {
    while (!abort.signal.aborted) {
      let why = "the stream ended";
      try {
        const headers: Record<string, string> = { Accept: "text/event-stream" };
        if (parser.lastId) headers["Last-Event-ID"] = parser.lastId;
        const r = await fetchFn(url, { headers, signal: abort.signal, cache: "no-store" });
        if (!r.ok || !r.body) throw new Error(`HTTP ${r.status}`);
        failures = 0;
        h.onConnection(true);
        const reader = r.body.pipeThrough(new TextDecoderStream()).getReader();
        for (;;) {
          const { done, value } = await reader.read();
          if (done) break;
          for (const e of parser.push(value)) h.onEvent(e);
        }
      } catch (e) {
        if (abort.signal.aborted) return;
        why = e instanceof Error ? e.message : String(e);
      }
      failures += 1;
      h.onConnection(false, why);
      await new Promise((res) => setTimeout(res, backoff(failures, parser.retry)));
    }
  })();
  return () => abort.abort();
}
