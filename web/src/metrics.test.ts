import test from "node:test";
import assert from "node:assert/strict";
import { compactReason, dayAxisTicks, niceTicks, budgetAxisMax, codeSpans, cycleAxisCap, plural, prLabel, topReasons, utc, blockedRows, budgetRows, compact, cycleBars, cycleShares, timeShares, closeToBudget, problemDays, problemTotal, duration, fraction, gaps, unavailable, nowSummary, shortDay, type CycleRow, type Metrics, type Section } from "./metrics.ts";
import type { TicketList } from "./model.ts";

const ok: Section = { needs: [], available: true, unavailable: [] };

function metrics(o: Partial<Metrics> = {}): Metrics {
  return {
    range: "7d",
    days: ["2026-11-27"],
    from: "",
    now: "",
    sources: { regisseur: { loaded: true, available: true, error: null }, mime: { loaded: true, available: true, error: null } },
    post84_since: null,
    range_has_pre84_events: false,
    interrupted_turns: 0,
    throughput: ok,
    cycle: ok,
    usage: ok,
    blocked: ok,
    problems: ok,
    failed_ready: ok,
    refusals: { mime: ok, barre: { available: true } },
    ...o,
  };
}

test("durations are short and say unknown when they are", () => {
  assert.equal(duration(45), "45s");
  assert.equal(duration(12 * 60), "12m");
  assert.equal(duration(3 * 3600 + 5 * 60), "3h 05m");
  assert.equal(duration(2 * 86400 + 4 * 3600), "2d 4h");
  assert.equal(duration(null), "unknown");
});

test("big numbers are compact", () => {
  assert.equal(compact(950), "950");
  assert.equal(compact(1500), "1.5k");
  assert.equal(compact(12_300), "12.3k");
  assert.equal(compact(4_560_000), "4.56M");
  assert.equal(compact(undefined), "unknown");
  assert.equal(shortDay("2026-11-27"), "11-27");
});

test("a fraction of a budget needs a budget", () => {
  assert.equal(fraction(50, 200), 0.25);
  assert.equal(fraction(50, null), undefined);
  assert.equal(fraction(50, 0), undefined);
});

const row = (o: Partial<CycleRow>): CycleRow => ({ ticket: "t", done_at: "", start_basis: "seen", cycle_s: 3600, agent_s: 1800, human_s: 900, other_s: 900, ...o });

test("cycle bars are in hours and leave out what has no start", () => {
  const bars = cycleBars([row({ ticket: "a" }), row({ ticket: "b", cycle_s: null, other_s: null, start_basis: "none" })]);
  assert.deepEqual(bars, [{ ticket: "a", agent: 0.5, human: 0.25, other: 0.25 }]);
});

test("the shares of the cycle add up to one", () => {
  const s = cycleShares([row({}), row({ cycle_s: 7200, agent_s: 3600, human_s: 3600, other_s: 0 })])!;
  assert.equal(s.agent + s.human + s.other, 1);
  assert.equal(s.agent, 5400 / 10800);
  assert.equal(cycleShares([]), undefined);
});

test("blocked reasons are sorted, and say what a kind means", () => {
  const rows = blockedRows({ unknown: 1, "budget-tokens": 3, "turn-timeout": 1 });
  assert.deepEqual(rows.map((r) => r.kind), ["budget-tokens", "turn-timeout", "unknown"]);
  assert.equal(rows[0].label, "token budget spent");
  assert.match(rows[2].label, /no kind recorded/);
  assert.deepEqual(blockedRows(undefined), []);
});

test("tickets are ordered by how much of a budget they used, and one with no budget has none", () => {
  const rows = budgetRows([
    { ticket: "a", turns: 1, tokens: 1, turns_total: 3, tokens_total: 100, budget_turns: 30, budget_tokens: 1000, state: "done" },
    { ticket: "b", turns: 1, tokens: 1, turns_total: 3, tokens_total: 900, budget_turns: 30, budget_tokens: 1000, state: "done" },
    { ticket: "c", turns: 1, tokens: 1, turns_total: 3, tokens_total: 5, budget_turns: null, budget_tokens: null, state: "done" },
  ]);
  assert.deepEqual(rows.map((r) => [r.ticket, r.tokens, r.known]), [["b", 90, true], ["a", 10, true], ["c", undefined, false]]);
});

test("what can't be computed is said, and only when it is the case", () => {
  assert.deepEqual(gaps(metrics()), []);
  const g = gaps(
    metrics({
      range_has_pre84_events: true,
      post84_since: "2026-11-27T08:00:00Z",
      cycle: { ...ok, without_start: 2, start_in_flight: 1 },
      usage: { ...ok, gaps: { turns_without_split: 4, turns_without_tokens: 1, agent_days_without_budget: 2 } },
      blocked: { ...ok, by_kind: { unknown: 3 } },
      failed_ready: { ...ok, check_before_kind: 5 },
      interrupted_turns: 1,
    }),
  );
  const all = g.join("\n");
  assert.match(all, /Before 2026-11-27 08:00 UTC/);
  assert.match(all, /2 finished tickets have no start/);
  assert.match(all, /1 cycle time starts when the ticket went in-flight/);
  assert.match(all, /4 turns have a token total but no split/);
  assert.match(all, /1 turn reports no tokens/);
  assert.match(all, /2 agent-days have no budget/);
  assert.match(all, /3 blocks have no kind/);
  assert.match(all, /\(5 here\) are counted as checks/);
  assert.match(all, /1 turn was cut short/);
});

test("a section that is unavailable says nothing about its gaps and the tool is named", () => {
  const down = { needs: ["mime"], available: false, unavailable: ["mime"] };
  const m = metrics({ cycle: down, refusals: { mime: down, barre: {} } });
  assert.deepEqual(unavailable(m), [{ tools: ["mime"], titles: ["Cycle time", "mime's refusals"] }]);
  assert.deepEqual(gaps(m), []);
});

test("the live part: agents, queue, review and blocked with their reasons", () => {
  const list: TicketList = {
    slots: { max: 3, used: 2 },
    queue: ["q1", "q2"],
    tickets: [
      { ticket: "a", state: "in-flight", agents: [{ role: "worker", vm: "v1", status: "active", turns: 1, tokens: 1, in_turn: true }] },
      { ticket: "b", state: "review", pull_request: "https://github.com/x/y/pull/1", agents: [] },
      { ticket: "c", state: "blocked", reason: "budget: turns", agents: [{ role: "worker", vm: "v2", status: { blocked: { reason: "x" } }, turns: 1, tokens: 1, in_turn: false }] },
      { ticket: "d", state: "in-flight", agents: [{ role: "worker", vm: "v3", status: { blocked: { reason: "no progress" } }, turns: 1, tokens: 1, in_turn: false }] },
      { ticket: "e", state: "done" },
    ],
  };
  const n = nowSummary(list);
  assert.deepEqual([n.agents, n.inTurn, n.queue.length], [3, 1, 2]);
  assert.deepEqual(n.review.map((t) => t.ticket), ["b"]);
  assert.deepEqual(n.blocked.map((b) => [b.ticket, b.reason]), [["c", "budget: turns"], ["d", "no progress"]]);
  assert.equal(nowSummary(undefined).agents, 0);
});

test("one turn is not 1 turns", () => {
  assert.equal(plural(1, "turn"), "1 turn");
  assert.equal(plural(0, "turn"), "0 turns");
  assert.equal(plural(12, "turn"), "12 turns");
  assert.equal(plural(1234, "token"), "1,234 tokens");
});

test("a pull request is #n, and anything else stays as given", () => {
  assert.equal(prLabel("https://github.com/o/r/pull/85"), "#85");
  assert.equal(prLabel("https://github.com/o/r/pull/85/files"), "#85");
  assert.equal(prLabel("https://example.com/x"), "https://example.com/x");
});

test("times are UTC", () => {
  assert.equal(utc("2026-11-29T14:56:20-05:00"), "2026-11-29 19:56 UTC");
  assert.equal(utc("2026-11-29T14:56:20Z", true), "2026-11-29 14:56:20 UTC");
  assert.equal(utc("nope"), "");
  assert.equal(utc(null), "");
});

test("the budget axis always holds the 100% line", () => {
  assert.equal(budgetAxisMax([3, 8]), 100);
  assert.equal(budgetAxisMax([]), 100);
  assert.equal(budgetAxisMax([undefined, 42]), 100);
  assert.equal(budgetAxisMax([97, 134]), 140);
});

test("the cycle axis is capped only when one ticket would flatten the rest", () => {
  const b = (h: number) => ({ agent: h, human: 0, other: 0 });
  assert.equal(cycleAxisCap([b(1), b(2)]), undefined);
  assert.equal(cycleAxisCap([b(1), b(1.2), b(0.8), b(1.1), b(0.9)]), undefined);
  const cap = cycleAxisCap([b(0.5), b(0.7), b(1), b(0.4), b(1.2), b(0.9), b(6.9)]);
  assert.ok(cap !== undefined && cap >= 1 && cap < 6.9);
});

test("the most common refusals are short", () => {
  const long = "x".repeat(300);
  const out = topReasons([{ reason: long, count: 4 }, { reason: "a", count: 3 }, { reason: "b", count: 2 }, { reason: "c", count: 1 }]);
  assert.ok(out.length < 100);
  const a = `body doesn't match the schema of ready-for-review: at /: "head" is a required property; at /: Additional properties are not allowed ('commit' was unexpected)`;
  const b = `body doesn't match the schema of ready-for-review: at /: "summary" is a required property; at /: Additional properties are not allowed ('a', 'b' were unexpected)`;
  assert.equal(compactReason(a), "ready-for-review: missing head; unexpected commit");
  assert.equal(compactReason(b), "ready-for-review: missing summary; unexpected a, b");
  assert.equal(compactReason("plain"), "plain");
  assert.ok(out.endsWith("b (2)"));
  assert.ok(!out.includes("c (1)"));
});

test("backticks become code spans", () => {
  assert.deepEqual(codeSpans("only `since` here"), [["only ", false], ["since", true], [" here", false]]);
});

test("a day axis follows the bars, not the limit, and ends on round ticks", () => {
  const rows = [{ a: 100_000, b: 50_000, budget: 10_000_000 }, { a: 20, b: 5, budget: 10_000_000 }];
  assert.deepEqual(dayAxisTicks(rows, ["a", "b"]), [0, 50_000, 100_000, 150_000]);
  assert.deepEqual(niceTicks(15), [0, 5, 10, 15]);
  assert.deepEqual(niceTicks(7), [0, 2, 4, 6, 8]);
});

test("the time shares are whole per cents that add up to 100", () => {
  const s = timeShares([row({ cycle_s: 3, agent_s: 1, human_s: 1, other_s: 1 })])!;
  assert.equal(s.agent + s.human + s.other, 100);
  assert.equal(timeShares([]), undefined);
});

test("close to its budget: 50% of either, the larger named", () => {
  const t = (ticket: string, tokens: number, turns: number) => ({ ticket, turns, tokens, turns_total: turns, tokens_total: tokens, budget_turns: 10, budget_tokens: 100, state: null });
  assert.deepEqual(closeToBudget([t("a", 49, 4), t("b", 50, 1), t("c", 10, 9)]), [
    { ticket: "c", percent: 90, budget: "turns" },
    { ticket: "b", percent: 50, budget: "tokens" },
  ]);
});

test("problems per day stack four kinds; none is zero", () => {
  const m = metrics({
    days: ["2026-11-26", "2026-11-27"],
    blocked: { ...ok, by_kind: { other: 2 }, per_day: [{ day: "2026-11-26", blocks: 2 }] },
    failed_ready: { ...ok, per_day: [{ day: "2026-11-27", check: 1, nudge: 2, accepted: 0 }] },
    refusals: { mime: { ...ok, per_day: [{ day: "2026-11-27", refused: 4 }] }, barre: { available: true, per_day: [{ day: "2026-11-27", refused: 5 }] } },
  });
  const rows = problemDays(m);
  assert.deepEqual(rows.map((r) => [r.blocks, r.failed, r.mime, r.barre]), [[2, 0, 0, 0], [0, 3, 4, 5]]);
  assert.equal(problemTotal(rows), 14);
  assert.equal(problemTotal(problemDays(metrics())), 0);
});

test("the Agents card has a line per host with two, and none with one", async () => {
  const { hostLines, hostText } = await import("./metrics.ts");
  const two = {
    max: null,
    used: 3,
    hosts: [
      { name: "host-a", max: 4, used: 2, reachable: true, barre: { reachable: true, since: null } },
      { name: "host-b", max: 2, used: 1, reachable: true, barre: { reachable: false, since: "2026-12-25T10:02:00Z" } },
    ],
  };
  const lines = hostLines(two);
  assert.deepEqual(
    lines.map((l) => [l.name, l.used, l.max, l.reachable]),
    [
      ["host-a", 2, 4, true],
      ["host-b", 1, 2, false],
    ],
  );
  assert.equal(hostText(lines[0]), "host-a: 2 of 4 slots, reachable");
  assert.equal(hostText(lines[1]), "host-b: 1 of 2 slots, unreachable since 2026-12-25 10:02 UTC");
  // regisseur's own look counts too, and says no time.
  const reg = hostLines({ ...two, hosts: [two.hosts[0], { name: "host-b", max: 2, used: 0, reachable: false }] });
  assert.equal(hostText(reg[1]), "host-b: 0 of 2 slots, unreachable");
  // One host: the card is as it was.
  assert.deepEqual(hostLines({ max: null, used: 1, hosts: [two.hosts[0]] }), []);
  assert.deepEqual(hostLines({ max: null, used: 1, host: { max: 4, used: 1 } }), []);
  assert.deepEqual(hostLines(undefined), []);
});
