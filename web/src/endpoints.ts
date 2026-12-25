// The egress panel's counting: barre's lines as a table of endpoints. No DOM. One row is a name
// barre handed out (else the address and the name asked for), a lookup and a connection to it
// together; the columns are made here and the panel draws them.

import { isBarreRefusal, type BarreLine } from "./graph.ts";
import { LookupRefusals, barreReason } from "./model.ts";

const HOUR = 3600_000;
const DAY = 24 * HOUR;

export const WINDOWS = [
  { id: "1h", label: "1 h", ms: HOUR, bucket: 60_000 },
  { id: "24h", label: "24 h", ms: DAY, bucket: 30 * 60_000 },
  { id: "7d", label: "7 d", ms: 7 * DAY, bucket: 3 * HOUR },
] as const;
export type WindowId = (typeof WINDOWS)[number]["id"];
export const windowById = (id: WindowId) => WINDOWS.find((w) => w.id === id) ?? WINDOWS[0];

/** The lines `recent` asks for: a window that has more than this is counted by the server. */
export const RECENT_LINES = 5000;

const str = (v: unknown): string => (typeof v === "string" ? v : v == null ? "" : String(v));

/** The endpoint a line was headed for: the name, else the address and the name asked for (the port is a column of its own). */
export function endpointOf(l: BarreLine): string {
  const name = str(l.name);
  if (name) return name;
  const asked = str(l.sni) || str(l.host);
  const dest = str(l.dest);
  return [dest, asked && asked !== dest ? `(${asked})` : ""].filter(Boolean).join(" ");
}

export const lineTime = (l: BarreLine): number => Date.parse(str(l.at));

/** A line that is a connection or a lookup: the rest (a close, a request, a policy) isn't one more connection. */
const counted = (l: BarreLine) => l.event === undefined || l.event === "connect" || l.event === "dns";

export interface Row {
  key: string;
  ports: number[];
  /** Connections (and lookups) per bucket, and how many of them were refused. */
  conn: number[];
  refused: number[];
  connections: number;
  refusals: number;
  /** Bytes both ways over the window, when barre logs them. */
  bytes?: number;
  /** The last line's time (ms). */
  last: number;
  /** Seen in the window and not in the day before. */
  isNew: boolean;
  /** Why the last refusal was. */
  reason: string;
  agents: string[];
  /** The pool hosts the connections were made through; empty with one host, where lines carry none. */
  hosts: string[];
}

/** What `GET /api/egress?since=` answers for one endpoint. */
export interface CountedEndpoint {
  key: string;
  ports: number[];
  conn: number[];
  refused: number[];
  bytes: number | null;
  last: number;
  before: boolean;
  reason: string;
  agents: string[];
  /** Only with more than one host. */
  hosts?: string[];
}
export interface Counted {
  since: number;
  until: number;
  bucket: number;
  buckets: number;
  endpoints: CountedEndpoint[];
  through?: string | null;
  truncated?: boolean;
}

interface Acc extends Omit<Row, "isNew" | "connections" | "refusals" | "ports" | "agents" | "hosts"> {
  ports: Set<number>;
  agents: Set<string>;
  hosts: Set<string>;
  before: boolean;
  seen: boolean;
}

/** Counts lines (or a server's counts) of the window `[from, to)` into rows. */
export class Tally {
  readonly n: number;
  readonly from: number;
  readonly to: number;
  readonly bucket: number;
  private acc = new Map<string, Acc>();
  private repeats = new LookupRefusals();
  constructor(from: number, to: number, bucket: number) {
    this.from = from;
    this.to = to;
    this.bucket = bucket;
    this.n = Math.max(1, Math.ceil((to - from) / bucket));
  }
  private row(key: string): Acc {
    let r = this.acc.get(key);
    if (!r) {
      r = { key, ports: new Set(), conn: new Array(this.n).fill(0), refused: new Array(this.n).fill(0), last: 0, reason: "", agents: new Set(), hosts: new Set(), before: false, seen: false };
      this.acc.set(key, r);
    }
    return r;
  }
  /** Lines come oldest first; the A and AAAA lines of one refused lookup are one refusal. */
  add(l: BarreLine): void {
    const at = lineTime(l);
    const key = endpointOf(l);
    if (!key || Number.isNaN(at) || at >= this.to || at < this.from - DAY) return;
    if (l.event === "request" || l.event === "policy") return;
    if (at < this.from) {
      if (counted(l)) this.row(key).before = true;
      return;
    }
    if (!counted(l)) {
      const b = (typeof l.bytes_up === "number" ? l.bytes_up : 0) + (typeof l.bytes_down === "number" ? l.bytes_down : 0);
      if (typeof l.bytes_up === "number" || typeof l.bytes_down === "number") {
        const r = this.row(key);
        r.bytes = (r.bytes ?? 0) + b;
      }
      return;
    }
    if (this.repeats.repeats(l)) return;
    const r = this.row(key);
    const i = Math.min(this.n - 1, Math.floor((at - this.from) / this.bucket));
    r.conn[i]++;
    r.seen = true;
    if (isBarreRefusal(l)) {
      r.refused[i]++;
      r.reason = barreReason(l);
    }
    if (typeof l.port === "number" && l.event !== "dns") r.ports.add(l.port);
    if (l.vm) r.agents.add(String(l.vm));
    if (typeof l.pool_host === "string" && l.pool_host) r.hosts.add(l.pool_host);
    r.last = Math.max(r.last, at);
  }
  addAll(lines: BarreLine[]): void {
    for (const l of [...lines].sort((a, b) => lineTime(a) - lineTime(b))) this.add(l);
  }
  /** The server's counts of the same window (the same bucket). */
  addCounts(c: Counted): void {
    for (const e of c.endpoints) {
      const r = this.row(e.key);
      if (e.before) r.before = true;
      if (e.conn.length === 0) continue;
      r.seen = true;
      for (let i = 0; i < this.n; i++) {
        r.conn[i] += e.conn[i] ?? 0;
        r.refused[i] += e.refused[i] ?? 0;
      }
      if (e.bytes !== null) r.bytes = (r.bytes ?? 0) + e.bytes;
      for (const p of e.ports) r.ports.add(p);
      for (const a of e.agents) r.agents.add(a);
      for (const h of e.hosts ?? []) r.hosts.add(h);
      if (e.last >= r.last) {
        r.last = e.last;
        if (e.reason) r.reason = e.reason;
      }
    }
  }
  rows(): Row[] {
    const out: Row[] = [];
    for (const a of this.acc.values()) {
      if (!a.seen) continue;
      const sum = (v: number[]) => v.reduce((x, y) => x + y, 0);
      out.push({ ...a, ports: [...a.ports].sort((x, y) => x - y), agents: [...a.agents].sort(), hosts: [...a.hosts].sort(), connections: sum(a.conn), refusals: sum(a.refused), isNew: !a.before });
    }
    return out;
  }
}

/**
 * Whether the table has a Host column: the pool has more than one host. The server tags a line with its host only
 * then (`pool_host`), so a row that has one says so; with one host nothing is added and the table is as it was.
 */
export function showHosts(rows: Row[]): boolean {
  return rows.some((r) => r.hosts.length > 0);
}

export type SortKey = "last" | "volume" | "refused" | "name";
export interface Sort {
  key: SortKey;
  /** Descending (the biggest, the newest first) or not. */
  desc: boolean;
}
export const DEFAULT_SORT: Sort = { key: "last", desc: true };

/** Sorted by a column; ties by name, so the order never shuffles. Refused endpoints aren't pinned: sorting by refused does that. */
export function sortRows(rows: Row[], { key, desc }: Sort): Row[] {
  const by: Record<SortKey, (r: Row) => number | string> = { last: (r) => r.last, volume: (r) => r.connections, refused: (r) => r.refusals, name: (r) => r.key };
  const v = by[key];
  const sign = desc ? -1 : 1;
  return [...rows].sort((a, b) => {
    const x = v(a);
    const y = v(b);
    const c = typeof x === "string" && typeof y === "string" ? x.localeCompare(y) : (x as number) - (y as number);
    return c * sign || a.key.localeCompare(b.key);
  });
}

/** A header click: the same column flips the order, a new one starts with the biggest (a name, the first). */
export function clickSort(s: Sort, key: SortKey): Sort {
  return s.key === key ? { key, desc: !s.desc } : { key, desc: key !== "name" };
}

/** Compact bytes: "512 B", "1.5 kB", "3.2 MB". */
export function bytesWord(n: number): string {
  if (n < 1000) return `${n} B`;
  const u = ["kB", "MB", "GB", "TB"];
  let v = n;
  let i = -1;
  do {
    v /= 1000;
    i++;
  } while (v >= 1000 && i < u.length - 1);
  return `${v >= 10 ? Math.round(v) : Math.round(v * 10) / 10} ${u[i]}`;
}

/** The points of a sparkline, `w` by `h`, the vertical scale shared by what is given (so the refused line is read against the connections). */
export function sparkPoints(values: number[], max: number, w: number, h: number): string {
  const step = values.length > 1 ? w / (values.length - 1) : 0;
  const top = Math.max(1, max);
  return values.map((v, i) => `${Math.round(i * step * 10) / 10},${Math.round((h - 1 - (v / top) * (h - 2)) * 10) / 10}`).join(" ");
}

/** The lines of one endpoint, newest first: the table's row opened. */
export function linesOf(lines: BarreLine[], key: string): BarreLine[] {
  return lines.filter((l) => endpointOf(l) === key).sort((a, b) => lineTime(b) - lineTime(a));
}

/**
 * Whether lines alone (the last RECENT_LINES of the record) tell the window and the day before it:
 * the record is all there, or the oldest line is before the day before.
 */
export function coversWindow(lines: BarreLine[], from: number): boolean {
  if (lines.length < RECENT_LINES) return true;
  const oldest = Math.min(...lines.map(lineTime).filter((t) => !Number.isNaN(t)));
  return oldest <= from - DAY;
}

/** Rows shown before "Show all". */
export const TOP_ROWS = 5;

/** The header's line: the sums of the rows of the window, the same rows the table draws. */
export function totals(rows: Row[]): { connections: number; refused: number } {
  return { connections: rows.reduce((s, r) => s + r.connections, 0), refused: rows.reduce((s, r) => s + r.refusals, 0) };
}

/** The rows to draw: the first `TOP_ROWS` of the sorted ones, or all when expanded. */
export function visibleRows(sorted: Row[], expanded: boolean): Row[] {
  return expanded ? sorted : sorted.slice(0, TOP_ROWS);
}
