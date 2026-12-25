import test from "node:test";
import assert from "node:assert/strict";
import { plainState, addedSince, attentionKey, between, doingNow, egressSummary, lastEvents, parseSel, selParam, withSel } from "./summary.ts";
import type { Attention, BarreLine } from "./graph.ts";

const NOW = Date.parse("2026-12-01T12:00:00Z");
const base = { state: "waiting" as const };

test("an agent in a turn says so", () => {
  assert.equal(doingNow({ state: "turn" }, NOW), "in a turn");
});

test("an agent waiting for an answer says since when", () => {
  assert.equal(doingNow({ state: "question", question: { id: "q", text: "?", at: NOW - 125_000 } }, NOW), "waiting for your answer for 2m");
  assert.equal(doingNow({ state: "question", question: { id: "q", text: "?" } }, NOW), "waiting for your answer");
});

test("a parked agent says why and since when, a quiet one doesn't claim to be parked", () => {
  assert.equal(doingNow({ ...base, parked: { since: NOW - 3_600_000, reason: "review" } }, NOW), "parked for 1h 0m: review");
  assert.equal(doingNow(base, NOW), "waiting for work");
});

test("a failing wake comes before the state it sits beside", () => {
  assert.equal(doingNow({ ...base, parked: { reason: "idle" }, wakeFailing: { since: NOW - 60_000, error: "no disk" } }, NOW), "can't wake for 1m: no disk");
});

test("a blocked agent gives its reason", () => {
  assert.equal(doingNow({ state: "blocked", reason: "needs a key" }, NOW), "blocked: needs a key");
});

test("the last three events are the last three rows of the timeline, oldest first", () => {
  const ev = ["a", "b", "c", "d", "e"].map((x, i) => ({ id: x, at: `2026-12-01T10:0${i}:00Z`, event: "ticket.state", to: `s-${x}`, from: "q" }));
  const rows = lastEvents([{ event: "ticket.seen", at: "2026-12-01T09:00:00Z" }, ...ev]);
  assert.equal(rows.length, 3);
  assert.deepEqual(rows.map((r) => r.key), ["c", "d", "e"]);
  assert.equal(lastEvents([]).length, 0);
  assert.equal(lastEvents(ev.slice(0, 2)).length, 2);
});

const line = (name: string, at: number, extra: Partial<BarreLine> = {}): BarreLine => ({ id: `${name}-${at}`, vm: "v", name, port: 443, decision: "allow", at: new Date(at).toISOString(), ...extra });

test("the egress summary has the five busiest endpoints with their refusals", () => {
  const lines: BarreLine[] = [];
  const hit = (name: string, n: number, refused = 0) => {
    for (let i = 0; i < n; i++) lines.push(line(name, NOW - 7_200_000 - i * 1000, i < refused ? { decision: "deny", reason: "not allowed" } : {}));
  };
  hit("a.example", 9, 2);
  hit("b.example", 8);
  hit("c.example", 7);
  hit("d.example", 6);
  hit("e.example", 5);
  hit("f.example", 1);
  const s = egressSummary(lines, NOW);
  assert.deepEqual(s.top.map((r) => r.name), ["a.example", "b.example", "c.example", "d.example", "e.example"]);
  assert.deepEqual(s.top[0], { name: "a.example", count: 9, refused: 2 });
  assert.equal(s.refusedLastHour, 0, "those were two hours ago");
});

test("the refusals in the last hour count only that hour", () => {
  const s = egressSummary([line("a.example", NOW - 600_000, { decision: "deny" }), line("b.example", NOW - 3_000_000, { decision: "deny" }), line("a.example", NOW - 4_000_000, { decision: "deny" }), line("a.example", NOW - 60_000)], NOW);
  assert.equal(s.refusedLastHour, 2);
  assert.equal(s.top[0].name, "a.example");
  assert.equal(s.top[0].refused, 2);
  assert.deepEqual(egressSummary([], NOW), { top: [], refusedLastHour: 0 });
});

test("?sel= round-trips an agent, an edge and a hub", () => {
  for (const [value, sel] of [
    ["agent:vm-a", { node: "agent:vm-a" }],
    ["edge:vm-a:human", { edge: "vm-a|human", vm: "vm-a", hub: "human" }],
    ["edge:vm-a:barre", { edge: "vm-a|barre", vm: "vm-a", hub: "barre" }],
    ["hub:system", { node: "system" }],
    ["hub:barre", { node: "barre" }],
  ] as const) {
    assert.deepEqual(parseSel(value), sel);
    assert.equal(selParam(sel), value);
    assert.deepEqual(parseSel(new URLSearchParams(withSel("", sel)).get("sel")), sel);
  }
  assert.equal(withSel("", { node: "agent:vm-a" }), "?sel=agent:vm-a");
});

test("?sel= with nonsense is no selection, and other parameters are kept", () => {
  for (const v of [null, "", "agent:", "hub:nobody", "edge:vm-a:nobody", "edge:vm-a", "x"]) assert.equal(parseSel(v), undefined, String(v));
  assert.equal(withSel("?replay=generated&sel=hub:human", { node: "agent:vm-b" }), "?replay=generated&sel=agent:vm-b");
  assert.equal(withSel("?replay=generated&sel=hub:human", undefined), "?replay=generated");
  assert.equal(withSel("?sel=hub:human", undefined), "");
});

const item = (kind: Attention["kind"], vm: string, at: number): Attention => ({ kind, target: { node: `agent:${vm}` }, vm, ticket: vm, text: "t", at });

test("the back button counts only what came after the summary opened", () => {
  const before = [item("question", "a", 1), item("blocked", "b", 2)];
  const opened = new Set(before.map(attentionKey));
  assert.equal(addedSince(opened, before), 0);
  assert.equal(addedSince(opened, [...before, item("question", "c", 3)]), 1);
  assert.equal(addedSince(opened, [...before, item("question", "c", 3), item("refused", "d", 4)]), 2);
  // One that was answered is no addition; one that stays isn't counted again with a longer wait.
  assert.equal(addedSince(opened, [{ ...before[0], waited: 90_000 }]), 0);
  assert.equal(addedSince(new Set(), []), 0);
});

test("messages between an agent and a hub: the count and the last one", () => {
  const m = (id: string, from: string, to: string, type = "note") => ({ id, from, to, type, at: `2026-12-01T10:0${id}:00Z` });
  const r = between([m("1", "worker:vm-a", "human", "question"), m("2", "human", "worker:vm-a", "answer"), m("3", "worker:vm-b", "human"), m("4", "worker:vm-a", "system", "progress")], "vm-a", "human");
  assert.equal(r.count, 2);
  assert.equal(r.last?.type, "answer");
  assert.deepEqual(between([], "vm-a", "human"), { count: 0, last: undefined });
});

test("Now is left out when it only repeats the state chip", () => {
  assert.equal(plainState({ state: "turn" }), true);
  assert.equal(plainState({ state: "waiting" }), true);
  assert.equal(plainState({ state: "waiting", parked: { reason: "idle" } }), false);
  assert.equal(plainState({ state: "turn", wakeFailing: { error: "x" } }), false);
  assert.equal(plainState({ state: "question" }), false);
  assert.equal(plainState({ state: "blocked" }), false);
});
