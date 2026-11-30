// A busy day of the agents' traffic, made up: the lines `GET /api/stream` sends (regisseur's
// events, mime's records, each as {source, id, event}) and barre's refusals as `GET /api/history`
// gives them, in time order. Seeded, so a test or a measurement sees the same day again.
//
// Nothing here is read from an instance: the names (`gen-007`, `vm-3fa2`), the text and the
// shapes are made up, and the shapes follow docs/design/regisseur.md and mime.md. It imports
// nothing, so the page can load it for `?replay=generated` and node can run it.

export interface DayLine {
  source: "regisseur" | "mime" | "barre";
  id: string;
  event: Record<string, unknown>;
}

export interface DayOptions {
  seed?: number;
  /** The UTC day, `YYYY-MM-DD`. A made-up one by default. */
  day?: string;
  /** How many tickets (one agent each). */
  tickets?: number;
}

export const DEFAULT_DAY = "2026-01-15";

/** A small seeded generator (mulberry32): 0 <= n < 1. */
export function rng(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const CROCKFORD = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/** A ULID for a time, with `n` in its random part: ids in one millisecond sort by `n`. */
export function ulid(ms: number, n: number): string {
  let t = "";
  for (let i = 9, v = ms; i >= 0; i--, v = Math.floor(v / 32)) t = CROCKFORD[v % 32] + t;
  let r = "";
  for (let i = 0, v = n; i < 16; i++, v = Math.floor(v / 32)) r = CROCKFORD[v % 32] + r;
  return t + r;
}

interface Raw {
  at: number;
  source: DayLine["source"];
  event: Record<string, unknown>;
  /** A name for the line, which a later line's `refs` may use until ids are made. */
  key?: string;
}

const MIN = 60_000;
const BLOCK_KINDS = ["budget-turns", "budget-tokens", "turn-timeout", "turn-failed", "no-progress", "vm-gone", "other"];
const REFUSALS = ["no such recipient", "unknown type", "not declared for this channel", "body breaks its schema"];

export function generateDay(opts: DayOptions = {}): DayLine[] {
  const day = opts.day ?? DEFAULT_DAY;
  const rand = rng(opts.seed ?? 1);
  const int = (a: number, b: number) => a + Math.floor(rand() * (b - a + 1));
  const chance = (p: number) => rand() < p;
  const pick = <T>(xs: T[]): T => xs[Math.floor(rand() * xs.length)];
  const midnight = Date.parse(`${day}T00:00:00Z`);
  const end = midnight + 24 * 60 * MIN;
  const raws: Raw[] = [];
  const iso = (ms: number) => new Date(ms).toISOString().replace(".000Z", "Z");
  const reg = (at: number, event: Record<string, unknown>) => raws.push({ at, source: "regisseur", event: { v: 1, ...event } });
  const msg = (at: number, from: string, to: string, type: string, body: Record<string, unknown>, extra: Record<string, unknown> = {}, key?: string) =>
    raws.push({ at, source: "mime", key, event: { from, to, type, refs: [], outcome: "accepted", body, ...extra } });
  let msgNo = 0;
  const ref = () => `gen-msg-${++msgNo}`;

  const total = opts.tickets ?? 70;
  for (let k = 0; k < total; k++) {
    const t = `gen-${String(k + 1).padStart(3, "0")}`;
    const vm = `vm-${int(0x1000, 0xffff).toString(16)}-${k}`;
    const who = `worker:${vm}`;
    // Most start around the middle of the afternoon (the busy hour is 14:00 to 15:00), the rest across the day.
    let at = chance(0.55) ? midnight + (13 * 60 + int(0, 100)) * MIN + int(0, 59) * 1000 : midnight + int(5 * 60, 21 * 60) * MIN + int(0, 59) * 1000;
    const state = (to: string, from: string, why: string, extra: Record<string, unknown> = {}) => {
      reg(at, { event: "ticket.state", ticket: t, from, to, why, by: "regisseur", ...extra });
    };
    reg(at, { event: "ticket.seen", ticket: t, state: "queued" });
    at += int(1, 20) * 1000;
    reg(at, { event: "agent.spawned", ticket: t, vm, role: "worker", budget: { turns: 40, tokens: 4_000_000, turn_minutes: 30 } });
    state("in-flight", "queued", "slot free");
    msg(at + 500, "system", who, "task", { ticket: t, title: "generated ticket", text: "generated" }, { refs: [`/tickets/${t}.md`] });
    at += 5000;

    const cancelled = chance(0.04);
    let turn = 0;
    let reviews = 0;
    let finished = false;
    while (!finished && at < end - 5 * MIN) {
      turn += 1;
      reg(at, { event: "turn.started", ticket: t, vm, turn });
      const dur = int(2, 14) * MIN + int(0, 59) * 1000;
      const turnEnd = at + dur;
      for (let i = int(1, 4); i > 0; i--) msg(at + int(1000, dur - 1000), who, "system", "progress", { text: "generated" });
      // Messages the agent isn't allowed to send, and connections barre refuses.
      if (chance(0.08)) msg(at + int(1000, dur - 1000), who, pick(["ghost", "nobody"]), "progress", {}, { outcome: "refused", reason: pick(REFUSALS) });
      for (let i = 0; i < int(0, 5); i++) {
        const on = at + int(0, dur);
        raws.push({
          at: on,
          source: "barre",
          event: { vm, name: pick(["registry.example", "mirror.example", "forge.example", "elsewhere.example"]), port: 443, decision: "refuse", reason: pick(["not allowed for this role", "not in the list"]), bytes: 0 },
        });
      }
      const tokens = int(40_000, 400_000);
      const ended = (extra: Record<string, unknown>) =>
        reg(turnEnd, { event: "turn.ended", ticket: t, vm, role: "worker", turn, seconds: Math.round(dur / 1000), failed: false, tokens, tokens_in: Math.round(tokens * 0.3), tokens_out: Math.round(tokens * 0.1), tokens_cache_write: Math.round(tokens * 0.1), tokens_cache_read: Math.round(tokens * 0.5), asked: null, ready: false, ...extra });
      at = turnEnd;
      const roll = rand();
      if (roll < 0.17) {
        // A question, and a wait for the human.
        const q = ref();
        msg(at, who, "human", "question", { text: "generated question" }, {}, q);
        ended({ asked: q });
        const wait = (chance(0.2) ? int(60, 300) : int(2, 40)) * MIN;
        at += wait;
        if (at >= end - 5 * MIN) break;
        msg(at, "human", who, "answer", { text: "generated answer" }, { via: "viewer", refs: [q] });
        at += 2000;
      } else if (roll < 0.25) {
        // A turn that ends with nothing: nudged once.
        ended({});
        at += 1000;
        reg(at, { event: "not-ready", ticket: t, vm, reason: "no question and no ready-for-review", kind: "nudge" });
        msg(at, "system", who, "not-ready", { reason: "you ended your turn without asking or sending ready-for-review" });
        at += 3000;
      } else if (roll < 0.31 && !cancelled) {
        ended({ failed: chance(0.5) });
        at += 1000;
        const kind = pick(BLOCK_KINDS);
        reg(at, { event: "agent.blocked", ticket: t, vm, reason: kind, kind });
        state("blocked", "in-flight", kind, { kind });
        if (chance(0.5)) {
          // The human unblocks it later.
          at += int(10, 120) * MIN;
          if (at >= end - 5 * MIN) break;
          reg(at, { event: "ticket.state", ticket: t, from: "blocked", to: "in-flight", why: "the human set it to in-flight", by: "human" });
          at += 3000;
        } else {
          finished = true;
        }
      } else if (roll < 0.62 || turn >= 12) {
        // Ready for review: the check may refuse it first.
        ended({ ready: true });
        at += 2000;
        if (chance(0.25)) {
          msg(at, who, "system", "ready-for-review", { pull_request: `/pulls/${k + 1}`, head: "0".repeat(40), summary: "generated" }, { outcome: "refused", reason: "check failed" });
          reg(at, { event: "not-ready", ticket: t, vm, reason: "check failed", kind: "check" });
          msg(at + 500, "system", who, "not-ready", { reason: "the check failed" });
          at += int(3, 12) * MIN;
          continue;
        }
        msg(at, who, "system", "ready-for-review", { pull_request: `/pulls/${k + 1}`, head: "0".repeat(40), summary: "generated" });
        reg(at, { event: "message", type: "ready-for-review", from: who, vm, ticket: t });
        state("review", "in-flight", "ready-for-review");
        at += int(5, 90) * MIN;
        if (at >= end - 5 * MIN) break;
        if (reviews < 2 && chance(0.45)) {
          reviews += 1;
          msg(at, "system", who, "review", { pull_request: `/pulls/${k + 1}`, review: "generated", state: "changes-requested", by: "human" });
          reg(at, { event: "review.submitted", ticket: t, vm, state: "changes-requested" });
          at += 1000;
          reg(at, { event: "ticket.state", ticket: t, from: "review", to: "in-flight", why: "changes requested", by: "regisseur" });
          at += 3000;
        } else {
          if (chance(0.15)) {
            msg(at, "system", who, "conflict", { pull_request: `/pulls/${k + 1}`, main: "1".repeat(40), files: ["generated"] });
            reg(at, { event: "conflict", ticket: t, vm, files: 1 });
            at += int(2, 8) * MIN;
          }
          at += int(1, 5) * MIN;
          reg(at, { event: "ticket.state", ticket: t, from: "review", to: "done", why: "merged", by: "regisseur" });
          finished = true;
        }
      } else {
        ended({});
        at += int(1, 5) * 1000;
        if (cancelled && turn >= 2) {
          reg(at, { event: "ticket.state", ticket: t, from: "in-flight", to: "cancelled", why: "stopped by the human", by: "human", via: "viewer" });
          finished = true;
        }
      }
    }
    if (finished) reg(at + 1000, { event: "agent.removed", ticket: t, vm, role: "worker" });
  }

  // In time order, regisseur's first at a tie, then ids: ids climb with time, as ULIDs do.
  const rank = { regisseur: 0, mime: 1, barre: 2 };
  // Times to the second, as the tools write them, and ids that keep the order inside it.
  for (const r of raws) r.at = Math.floor(r.at / 1000) * 1000;
  const kept = raws.filter((r) => r.at >= midnight && r.at < end).sort((a, b) => a.at - b.at || rank[a.source] - rank[b.source]);
  const ids = new Map<string, string>();
  kept.forEach((r, n) => r.key && ids.set(r.key, ulid(r.at, n + 1)));
  return kept.map((r, n) => {
    const id = ulid(r.at, n + 1);
    const event: Record<string, unknown> = { id, at: iso(r.at), ...r.event };
    if (Array.isArray(event.refs)) event.refs = event.refs.map((x) => ids.get(String(x)) ?? x);
    return { source: r.source, id, event };
  });
}
