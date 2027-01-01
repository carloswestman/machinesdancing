import assert from "node:assert/strict";
import { mock, test } from "node:test";
import { generateDay } from "../scripts/generate-day.ts";
import { barreReason, collapseLookups, type Agent } from "./model.ts";
import { GraphStore, edgeParts, isBarreRefusal, hit, hubRect, nodeId, walk, edgeId, type Selection } from "./graph.ts";
import type { ReplayLine } from "./replay.ts";
import { parseReplay } from "./replay.ts";
import { parse } from "./route.ts";

// The fixtures are dated 15 Jan 2026: the wall clock is pinned to the day after, so "now" is the same in any year.
mock.timers.enable({ apis: ["Date"], now: Date.UTC(2026, 0, 16) });

const line = (source: ReplayLine["source"], id: string, event: Record<string, unknown>): ReplayLine => ({ source, id, event });
const T = (min: number) => new Date(Date.UTC(2026, 0, 15, 12, min)).toISOString();
const spawn = (vm: string, ticket: string, min = 0) => line("regisseur", `r${vm}`, { event: "agent.spawned", at: T(min), vm, ticket, role: "worker" });

test("agents appear when spawned and go when removed; a node keeps its place", () => {
  const g = new GraphStore(true);
  g.apply(spawn("a", "t-a"));
  g.apply(spawn("b", "t-b"));
  const b = { ...g.nodes.get("b")! };
  g.apply(line("regisseur", "x", { event: "agent.removed", at: T(1), vm: "a", ticket: "t-a" }));
  assert.equal(g.nodes.size, 1);
  assert.deepEqual([g.nodes.get("b")!.x, g.nodes.get("b")!.y], [b.x, b.y]);
  assert.equal(g.edges.has(edgeId("a", "system")), false);
  // The freed place is the next agent's.
  g.apply(spawn("c", "t-c", 2));
  assert.equal(g.nodes.get("c")!.slot, 0);
});

test("states: turn, waiting, blocked", () => {
  const g = new GraphStore(true);
  g.apply(spawn("a", "t-a"));
  assert.equal(g.nodes.get("a")!.state, "waiting");
  g.apply(line("regisseur", "1", { event: "turn.started", at: T(1), vm: "a", ticket: "t-a", turn: 1 }));
  assert.equal(g.nodes.get("a")!.state, "turn");
  g.apply(line("regisseur", "2", { event: "agent.blocked", at: T(2), vm: "a", ticket: "t-a", reason: "budget-turns" }));
  assert.equal(g.nodes.get("a")!.state, "blocked");
  assert.equal(g.attention()[0].kind, "blocked");
});

test("a question stays until it is answered, and says how long it has waited; order: question, blocked, refusal", () => {
  const g = new GraphStore(true);
  g.apply(spawn("a", "t-a"));
  g.apply(spawn("b", "t-b"));
  g.apply(spawn("c", "t-c"));
  g.apply(line("regisseur", "k", { event: "agent.blocked", at: T(1), vm: "b", ticket: "t-b", reason: "other" }));
  g.apply(line("mime", "01ARZ3NDEKTSV4RRFFQ69G5FAV", { at: T(2), from: "worker:c", to: "nobody", type: "progress", outcome: "refused", reason: "no such recipient", body: {} }));
  const q = "01ARZ3NDEKTSV4RRFFQ69G5FAW";
  g.apply(line("mime", q, { id: q, at: T(3), from: "worker:a", to: "human", type: "question", outcome: "accepted", body: { text: "which?" } }));
  g.apply(line("regisseur", "e", { event: "turn.ended", at: T(10), vm: "a", ticket: "t-a", turn: 1, asked: q }));
  assert.equal(g.nodes.get("a")!.state, "question");
  g.apply(line("regisseur", "late", { event: "ticket.seen", at: T(12), ticket: "t-z" }));
  const items = g.attention();
  assert.deepEqual(items.map((i) => i.kind), ["question", "blocked", "refused"]);
  assert.ok(items[0].waited === undefined || items[0].waited >= 0);
  // An answer from the human closes it.
  g.apply(line("mime", "01ARZ3NDEKTSV4RRFFQ69G5FAX", { at: T(13), from: "human", to: "worker:a", type: "answer", outcome: "accepted", refs: [q], body: { text: "this" } }));
  assert.equal(g.nodes.get("a")!.question, undefined);
  assert.deepEqual(g.attention().map((i) => i.kind), ["blocked", "refused"]);
});

test("a message's refusal is marked on its edge, a barre refusal on the egress edge, a failed check on the node", () => {
  const g = new GraphStore(true);
  g.apply(spawn("a", "t-a"));
  g.apply(line("mime", "m1", { at: T(1), from: "worker:a", to: "system", type: "progress", outcome: "accepted", body: {} }));
  g.apply(line("mime", "m2", { at: T(2), from: "worker:a", to: "human", type: "progress", outcome: "refused", reason: "x", body: {} }));
  g.apply(line("barre", "b1", { at: T(3), vm: "a", name: "evil.example", port: 443, decision: "refuse", reason: "not in the list" }));
  g.apply(line("regisseur", "c", { event: "not-ready", at: T(4), vm: "a", ticket: "t-a", kind: "check", reason: "tests" }));
  assert.equal(g.count(g.edges.get("a|system")!), 1);
  assert.ok(g.marked(g.edges.get("a|human")!.lastRefusal));
  assert.ok(g.marked(g.edges.get("a|barre")!.lastRefusal));
  assert.ok(g.nodeRefusal(g.nodes.get("a")!));
  assert.equal(g.attention().filter((i) => i.kind === "refused").length, 3);
  assert.equal(g.egressOf("a").length, 1);
  // Old refusals stop being marked, and counts fall out of the window.
  g.apply(line("regisseur", "late", { event: "ticket.seen", at: T(59), ticket: "t-z" }));
  g.apply(line("regisseur", "later", { event: "ticket.seen", at: new Date(Date.UTC(2026, 0, 15, 14)).toISOString(), ticket: "t-y" }));
  assert.equal(g.attention().length, 0);
  assert.equal(g.count(g.edges.get("a|system")!), 0);
});

test("a replay keeps the ticket's details; a live store does not and never reads a replay's", () => {
  const g = new GraphStore(true);
  g.apply(spawn("a", "t-a"));
  g.apply(line("mime", "m0", { at: T(1), from: "system", to: "worker:a", type: "task", refs: ["/tickets/t-a.md"], outcome: "accepted", body: { title: "The title", text: "x" } }));
  g.apply(line("regisseur", "s", { event: "ticket.state", at: T(2), ticket: "t-a", from: "queued", to: "in-flight", why: "slot free" }));
  const t = g.ticket("t-a")!;
  assert.equal(t.title, "The title");
  assert.equal(t.state, "in-flight");
  assert.equal(g.messages("t-a").length, 1);
  assert.equal(g.events("t-a").length, 2);
  const live = new GraphStore(false);
  live.apply(spawn("a", "t-a"));
  live.apply(line("mime", "m0", { at: T(1), from: "system", to: "worker:a", type: "task", outcome: "accepted", body: {} }));
  assert.equal(live.messages("t-a").length, 0);
  // syncTickets brings in what the stream hasn't said, and does nothing in a replay.
  live.syncTickets([{ ticket: "t-b", state: "in-flight", agents: [{ role: "worker", vm: "b", status: "active", turns: 1, tokens: 2, in_turn: true, waiting_for_answer: "01ARZ3NDEKTSV4RRFFQ69G5FAW" }] }]);
  assert.equal(live.nodes.get("b")!.state, "question");
  g.syncTickets([{ ticket: "t-b", agents: [{ role: "worker", vm: "b", status: "active", turns: 0, tokens: 0, in_turn: false }] }]);
  assert.equal(g.nodes.has("b"), false);
});

test("text from agents is only ever text: nothing in the store is markup", () => {
  const g = new GraphStore(true);
  g.apply(spawn("<img src=x onerror=alert(1)>", "<b>t</b>"));
  const n = [...g.nodes.values()][0];
  assert.equal(n.ticket, "<b>t</b>");
});

test("hit-testing finds a node, then an edge; the keyboard walks hubs then agents", () => {
  const g = new GraphStore(true);
  g.apply(spawn("a", "t-a"));
  const n = g.nodes.get("a")!;
  assert.deepEqual(hit(g, n.x + 5, n.y + 5), { node: nodeId("a"), ticket: "t-a" });
  const h = hubRect(g, "system");
  assert.deepEqual(hit(g, h.x + 2, h.y + 2), { node: "system" });
  const e = hit(g, (n.x + 66 + h.x + 42) / 2, (n.y + 23 + h.y + 23) / 2);
  assert.ok(e && "edge" in e && e.edge === "a|system");
  assert.equal(hit(g, 5, 290), undefined);
  assert.deepEqual(walk(g).map((s: Selection) => ("node" in s ? s.node : s.edge)), ["human", "system", "barre", "agent:a"]);
});

test("the generated day at 140 tickets runs through the store", () => {
  const g = new GraphStore(true);
  let max = 0;
  for (const l of generateDay({ tickets: 140 }) as ReplayLine[]) {
    g.apply(l);
    max = Math.max(max, g.nodes.size);
  }
  assert.ok(max > 30);
  assert.ok(g.refusals.length > 0);
});

test("the routes: the graph is /, the tickets are /tickets, a ticket is /tickets/ID", () => {
  assert.deepEqual(parse("/"), { page: "home" });
  assert.deepEqual(parse("/tickets"), { page: "tickets" });
  assert.deepEqual(parse("/tickets/"), { page: "tickets" });
  assert.deepEqual(parse("/tickets/w4-graph"), { page: "ticket", id: "w4-graph" });
  assert.deepEqual(parse("/dashboard"), { page: "dashboard" });
});

test("a replay of the generated day at a scale", () => {
  assert.deepEqual(parseReplay("?replay=generated&tickets=140&speed=720"), { day: "generated", speed: 720, tickets: 140 });
  assert.ok("error" in (parseReplay("?replay=generated&tickets=0") ?? {}));
  assert.ok("error" in (parseReplay("?replay=generated&tickets=99999") ?? {}));
  assert.deepEqual(parseReplay("?replay=2026-01-15&tickets=5"), { day: "2026-01-15", speed: 1 });
  assert.deepEqual(parseReplay("?replay=generated&from=13&tickets=140"), { day: "generated", speed: 1, from: 13, tickets: 140 });
  assert.ok("error" in (parseReplay("?replay=generated&from=25") ?? {}));
});

test("the drawing runs on a context that records, for every state, without markup", async () => {
  const { drawGraph, describe } = await import("./graphDraw.ts");
  const calls: string[] = [];
  const ctx = new Proxy({}, {
    get: (_t, k: string) => (k === "measureText" ? (s: string) => ({ width: s.length * 6 }) : (...a: unknown[]) => void (k === "fillText" && calls.push(String(a[0])))),
    set: () => true,
  }) as unknown as CanvasRenderingContext2D;
  const g = new GraphStore(true);
  for (const v of ["a", "b", "c", "d", "e"]) g.apply(spawn(v, `t-${v}`));
  g.apply(line("regisseur", "1", { event: "turn.started", at: T(1), vm: "a", ticket: "t-a", turn: 1 }));
  g.apply(line("regisseur", "2", { event: "agent.blocked", at: T(1), vm: "b", ticket: "t-b", reason: "x" }));
  const q = "01ARZ3NDEKTSV4RRFFQ69G5FAW";
  g.apply(line("mime", q, { id: q, at: T(2), from: "worker:c", to: "human", type: "question", outcome: "accepted", body: { text: "?" } }));
  g.apply(line("mime", "m", { at: T(2), from: "worker:d", to: "human", type: "progress", outcome: "refused", reason: "r", body: {} }));
  g.apply(line("regisseur", "3", { event: "not-ready", at: T(3), vm: "e", ticket: "t-e", kind: "check", reason: "r" }));
  g.nodes.get("e")!.state = "gone";
  drawGraph(ctx, g, { node: "agent:a" }, { node: "human" }, g.now());
  assert.ok(calls.includes("t-a") && calls.some((c) => c.startsWith("?")) && calls.some((c) => c.includes("blocked")) && calls.some((c) => c.includes("✕")));
  assert.match(describe(g, { node: "agent:c", ticket: "t-c" }), /^t-c, question waiting, /);
});

// --- Motion ---
import { FLIGHT_MS, MAX_FLIGHTS, REFUSED_AT, TRANSITION_MS } from "./graph.ts";
import { drawMotion, drawGraph } from "./graphDraw.ts";

const mime = (id: string, m: Record<string, unknown>) => line("mime", id, { at: T(1), outcome: "accepted", body: {}, ...m });
const clocked = (replay = true) => {
  const g = new GraphStore(replay);
  const c = { t: 1000 };
  g.clock = () => c.t;
  return { g, c };
};

test("each message is a flight from its sender to its recipient; counts follow the same lines", () => {
  const { g } = clocked();
  g.apply(spawn("a", "t-a"));
  g.apply(mime("m1", { from: "worker:a", to: "system", type: "progress" }));
  g.apply(mime("m2", { from: "human", to: "worker:a", type: "answer" }));
  assert.deepEqual(g.flights.map((f) => [f.edge, f.dir, f.stopAt]), [[edgeId("a", "system"), "out", undefined], [edgeId("a", "human"), "in", undefined]]);
  assert.equal(g.count(g.edges.get(edgeId("a", "system"))!), 1);
  assert.equal(g.count(g.edges.get(edgeId("a", "human"))!), 1);
  assert.ok(g.edges.get(edgeId("a", "system"))!.heat > 0);
});

test("a refused message stops part way on its edge, and its mark stays; barre's refusal on the egress edge; a failed check on the node", () => {
  const { g } = clocked();
  g.apply(spawn("a", "t-a"));
  g.apply(mime("m1", { from: "worker:a", to: "human", type: "progress", outcome: "refused", reason: "no" }));
  g.apply(line("barre", "b1", { at: T(2), vm: "a", name: "evil.example", port: 443, decision: "deny" }));
  g.apply(line("barre", "b2", { at: T(2), vm: "a", name: "ok.example", port: 443, decision: "allow" }));
  g.apply(line("regisseur", "n", { event: "not-ready", at: T(3), vm: "a", ticket: "t-a", kind: "check", reason: "tests" }));
  assert.deepEqual(g.flights.map((f) => [f.hub, f.dir, f.stopAt]), [["human", "out", REFUSED_AT], ["barre", "out", REFUSED_AT]]);
  assert.equal(g.edges.get(edgeId("a", "human"))!.lastRefusal!.dir, "out");
  assert.equal(g.edges.get(edgeId("a", "barre"))!.lastRefusal!.kind, "barre");
  assert.equal(g.count(g.edges.get(edgeId("a", "barre"))!), 2); // the allowed one counts, and doesn't travel
  assert.equal(g.nodeRefusal(g.nodes.get("a")!), true);
  assert.equal(g.refusals.length, 3);
});

test("past the cap the oldest flights are dropped and the counts stay right", () => {
  const { g } = clocked();
  g.apply(spawn("a", "t-a"));
  for (let i = 0; i < MAX_FLIGHTS + 50; i++) g.apply(mime(`m${i}`, { at: T(1), from: "worker:a", to: "system", type: "progress" }));
  assert.equal(g.flights.length, MAX_FLIGHTS);
  assert.equal(g.count(g.edges.get(edgeId("a", "system"))!), MAX_FLIGHTS + 50);
});

test("arrived flights are dropped when the next one starts", () => {
  const { g, c } = clocked();
  g.apply(spawn("a", "t-a"));
  g.apply(mime("m1", { from: "worker:a", to: "system", type: "progress" }));
  c.t += FLIGHT_MS + 1;
  g.apply(mime("m2", { from: "worker:a", to: "system", type: "progress" }));
  assert.equal(g.flights.length, 1);
});

test("a state change transitions, a new agent appears and a removed one fades", () => {
  const { g, c } = clocked();
  g.apply(spawn("a", "t-a"));
  assert.equal(g.nodes.get("a")!.appearedAt, 1000);
  c.t = 5000;
  g.apply(line("regisseur", "1", { event: "turn.started", at: T(1), vm: "a", ticket: "t-a", turn: 1 }));
  const n = g.nodes.get("a")!;
  assert.deepEqual([n.prev, n.changedAt, n.state], ["waiting", 5000, "turn"]);
  g.apply(line("regisseur", "x", { event: "agent.removed", at: T(2), vm: "a", ticket: "t-a" }));
  assert.equal(g.leaving.length, 1);
  assert.equal(g.leaving[0].node.vm, "a");
  assert.ok(TRANSITION_MS > 0);
});

test("with motion off, lines only bump the counts and states change at once", () => {
  const { g } = clocked();
  g.animate = false;
  g.apply(spawn("a", "t-a"));
  g.apply(line("regisseur", "1", { event: "turn.started", at: T(1), vm: "a", ticket: "t-a", turn: 1 }));
  g.apply(mime("m1", { from: "worker:a", to: "system", type: "progress" }));
  g.apply(mime("m2", { from: "worker:a", to: "system", type: "progress", outcome: "refused" }));
  g.apply(line("regisseur", "x", { event: "agent.removed", at: T(2), vm: "a", ticket: "t-a" }));
  assert.deepEqual([g.flights.length, g.leaving.length], [0, 0]);
  assert.equal(g.edges.size, 0);
  const h = new GraphStore(true);
  h.animate = false;
  h.apply(spawn("b", "t-b"));
  h.apply(line("regisseur", "1", { event: "turn.started", at: T(1), vm: "b", ticket: "t-b", turn: 1 }));
  h.apply(mime("m1", { from: "worker:b", to: "system", type: "progress" }));
  const e = h.edges.get(edgeId("b", "system"))!;
  assert.deepEqual([h.nodes.get("b")!.state, h.nodes.get("b")!.prev, h.nodes.get("b")!.appearedAt, h.flights.length, e.heat, h.count(e)], ["turn", undefined, undefined, 0, 0, 1]);
});

// A canvas context that records what is drawn.
function recorder() {
  const calls: string[] = [];
  const ctx = new Proxy({}, { get: (_t, k: string) => (k === "measureText" ? () => ({ width: 40 }) : (...a: unknown[]) => void calls.push(`${k}${typeof a[0] === "string" ? ":" + a[0] : ""}`)), set: () => true });
  return { ctx: ctx as unknown as CanvasRenderingContext2D, calls };
}
(globalThis as { Path2D?: unknown }).Path2D ??= class { moveTo() {} lineTo() {} arc() {} };

test("drawing: a message in flight is a dot only with motion; a refusal's mark shows either way", () => {
  for (const animate of [true, false]) {
    const { g, c } = clocked();
    g.apply(spawn("a", "t-a"));
    g.animate = animate;
    g.apply(mime("m1", { at: new Date().toISOString(), from: "worker:a", to: "system", type: "progress" }));
    g.apply(mime("m2", { at: new Date().toISOString(), from: "worker:a", to: "human", type: "progress", outcome: "refused" }));
    c.t += 60_000;
    const { ctx, calls } = recorder();
    drawGraph(ctx, g, undefined, undefined, g.now(), 1, c.t);
    assert.ok(calls.includes("fillText:✕"), "the mark");
    assert.equal(calls.filter((x) => x === "fill").length > 0, true);
    // Mid-flight.
    const g2 = clocked();
    g2.g.animate = animate;
    g2.g.apply(spawn("a", "t-a"));
    g2.g.apply(mime("m1", { from: "worker:a", to: "system", type: "progress" }));
    const r2 = recorder();
    assert.equal(drawMotion(r2.ctx, g2.g, g2.c.t + 300, 900, 600).moving, animate);
    assert.equal(drawMotion(r2.ctx, g2.g, g2.c.t + FLIGHT_MS + 1, 900, 600).moving, false);
    assert.equal(g2.g.flights.length, 0);
  }
});

test("a line naming an agent the graph doesn't know adds its node, its ticket unknown until a line names it", () => {
  const g = new GraphStore(false);
  // A day of mime lines only.
  const now = new Date().toISOString();
  g.apply(mime("m1", { at: now, from: "worker:vm1", to: "system", type: "progress" }));
  g.apply(mime("m2", { at: now, from: "human", to: "worker:vm2", type: "answer" }));
  assert.deepEqual([...g.nodes.keys()].sort(), ["vm1", "vm2"]);
  assert.equal(g.nodes.get("vm1")!.ticket, "");
  assert.equal(g.count(g.edges.get(edgeId("vm1", "system"))!), 1);
  assert.equal(g.count(g.edges.get(edgeId("vm2", "human"))!) + g.count(g.edges.get(edgeId("vm2", "system"))!), 1);
  // A regisseur event names the ticket.
  g.apply(line("regisseur", "e", { event: "turn.started", at: T(2), vm: "vm1", ticket: "t-1", turn: 1 }));
  assert.equal(g.nodes.get("vm1")!.ticket, "t-1");
  assert.equal(g.nodes.get("vm1")!.state, "turn");
  // An event with a vm the graph doesn't know adds it.
  g.apply(line("regisseur", "e2", { event: "turn.started", at: T(2), vm: "vm3", ticket: "t-3", turn: 1 }));
  assert.equal(g.nodes.get("vm3")!.ticket, "t-3");
  // A removed agent isn't brought back by a late line.
  g.apply(line("regisseur", "e3", { event: "agent.removed", at: T(3), vm: "vm3", ticket: "t-3" }));
  g.apply(mime("m3", { from: "worker:vm3", to: "system", type: "progress" }));
  assert.equal(g.nodes.has("vm3"), false);
  // The list names the ticket of one still unknown.
  g.syncTickets([{ ticket: "t-2", state: "active", agents: [{ role: "worker", vm: "vm2", status: "active", turns: 0, tokens: 0, in_turn: false, waiting_for_answer: null }] } as never]);
  assert.equal(g.nodes.get("vm2")!.ticket, "t-2");
});

test("a refused message's dot stops at its mark; the mark is drawn once it has stopped, with or without motion", () => {
  const { g, c } = clocked();
  g.apply(spawn("a", "t-a"));
  g.apply(mime("m1", { at: new Date().toISOString(), from: "worker:a", to: "human", type: "progress", outcome: "refused" }));
  const mark = () => {
    const r = recorder();
    drawGraph(r.ctx, g, undefined, undefined, g.now(), 1, c.t);
    return r.calls.filter((x) => x === "fillText:✕").length;
  };
  // On its way: the dot is on the layer over the scene, and the scene has the count's mark (✕ 1) but no stopped ✕ yet.
  c.t += 100;
  assert.deepEqual(drawMotion(recorder().ctx, g, c.t, 900, 600), { moving: true, landed: false, pulsing: true });
  const before = mark();
  c.t += FLIGHT_MS * REFUSED_AT;
  assert.equal(drawMotion(recorder().ctx, g, c.t, 900, 600).landed, true);
  assert.equal(mark(), before + 1);
  // Its trail stays where it stopped and fades; then nothing moves.
  assert.equal(drawMotion(recorder().ctx, g, c.t + 50, 900, 600).moving, true);
  assert.equal(drawMotion(recorder().ctx, g, c.t + FLIGHT_MS, 900, 600).moving, false);
});

test("the time bar's moment is the time the page tells; a reset forgets the lines and goes live again with the list", () => {
  const g = new GraphStore(false);
  g.syncTickets([{ ticket: "t-live", state: "in-flight", agents: [{ role: "worker", vm: "live-1", status: "active", turns: 0, tokens: 0, in_turn: false, waiting_for_answer: null }] } as never]);
  assert.ok(g.nodes.has("live-1"));
  g.reset(true);
  assert.equal(g.nodes.size, 0);
  g.animate = true;
  g.still = true;
  g.apply(spawn("a", "t-a"));
  g.apply(line("mime", "m1", { at: T(1), from: "worker:a", to: "human", type: "question", id: "m1", body: { text: "?" } }));
  assert.equal(g.flights.length, 0, "nothing travels while the bar is dragged");
  g.still = false;
  g.setTime(Date.parse(T(5)));
  assert.equal(g.now(), Date.parse(T(5)));
  g.reset(false);
  assert.equal(g.messages("t-a").length, 0);
  assert.ok(g.nodes.has("live-1") && !g.nodes.has("a"), "the live list comes back");
  assert.ok(Math.abs(g.now() - Date.now()) < 1000);
});

test("an agent whose ticket isn't known is told apart by its VM", () => {
  const g = new GraphStore(true);
  g.apply(line("mime", "m1", { at: T(1), from: "worker:vm-aaaa", to: "system", type: "progress" }));
  g.apply(line("mime", "m2", { at: T(1), from: "worker:vm-bbbb", to: "system", type: "progress" }));
  assert.deepEqual([...g.nodes.values()].map((n) => [n.vm, n.ticket]), [["vm-aaaa", ""], ["vm-bbbb", ""]]);
});

test("an agent known only from lines leaves after 30 minutes with none naming it, and comes back when one does", () => {
  const g = new GraphStore(true);
  g.apply(line("mime", "m1", { at: T(0), from: "worker:vm-old", to: "system", type: "progress" }));
  g.apply(spawn("kept", "t-k", 0));
  g.apply(line("mime", "m2", { at: T(20), from: "worker:kept", to: "system", type: "progress" }));
  assert.ok(g.nodes.has("vm-old"));
  g.apply(line("mime", "m3", { at: T(45), from: "worker:kept", to: "system", type: "progress" }));
  assert.ok(!g.nodes.has("vm-old"), "gone after a quiet stretch");
  assert.ok(g.nodes.has("kept"), "an agent the record spawned stays");
  g.apply(line("mime", "m4", { at: T(50), from: "worker:vm-old", to: "system", type: "progress" }));
  assert.ok(g.nodes.has("vm-old"), "back when a line names it");
  // With no line at all, the moment watched alone does it.
  g.setTime(Date.parse(T(120)));
  assert.ok(!g.nodes.has("vm-old"));
});

test("the system hub is called regisseur (control plane), and its id stays system", async () => {
  const { hubLabel, hubLines, HUBS } = await import("./graph.ts");
  assert.equal(hubLabel("system"), "regisseur (control plane)");
  assert.equal(hubLabel("barre"), "barre (egress)");
  assert.equal(hubLabel("human"), "human");
  assert.deepEqual(hubLines("system"), ["regisseur", "control plane"]);
  assert.ok(HUBS.includes("system"));
  const g = new GraphStore(true);
  g.apply(spawn("a", "t-a"));
  assert.ok(g.edges.has(edgeId("a", "system")), "edges still go to system");
});

test("a lead is an agent with its own look; its messages are edges", async () => {
  const { agentLook } = await import("./graph.ts");
  const g = new GraphStore(true);
  g.apply(line("regisseur", "l1", { event: "agent.spawned", at: T(0), vm: "L", ticket: "lead-1203-2031", role: "lead" }));
  g.apply(spawn("w", "t-w"));
  g.apply(line("mime", "m1", { at: T(1), from: "lead:L", to: "human", type: "question", outcome: "accepted" }));
  assert.deepEqual({ ...agentLook(g.nodes.get("L")!), color: undefined }, { doubleOutline: true, tag: "lead", color: undefined });
  assert.deepEqual({ ...agentLook(g.nodes.get("w")!), color: undefined }, { doubleOutline: false, color: undefined });
  assert.ok(g.edges.has(edgeId("L", "human")));
});

test("a lead that is told of a proposed ticket keeps its own ticket and role", async () => {
  const { agentLook } = await import("./graph.ts");
  for (const live of [true, false]) {
    const g = new GraphStore(!live);
    g.apply(line("regisseur", "l1", { event: "agent.spawned", at: T(0), vm: "L", ticket: "lead-1", role: "lead" }));
    g.apply(line("regisseur", "p1", { event: "proposer.notified", at: T(1), vm: "L", ticket: "t-prop" }));
    g.apply(line("regisseur", "p2", { event: "proposal.refused", at: T(2), vm: "L", ticket: "t-prop2" }));
    assert.equal(g.nodes.get("L")!.ticket, "lead-1");
    assert.deepEqual({ ...agentLook(g.nodes.get("L")!), color: undefined }, { doubleOutline: true, tag: "lead", color: undefined });
  }
});

test("a proposer event first naming a vm doesn't give it the proposed ticket; messages follow the lead's ticket", () => {
  const g = new GraphStore(false);
  g.apply(line("regisseur", "p1", { event: "proposer.notified", at: T(1), vm: "L", ticket: "t-prop" }));
  assert.equal(g.nodes.get("L")!.ticket, "");
  g.apply(line("regisseur", "t1", { event: "turn.started", at: T(2), vm: "L", ticket: "lead-1", turn: 1 }));
  assert.equal(g.nodes.get("L")!.ticket, "lead-1");
  g.apply(mime("m1", { at: T(3), from: "lead:L", to: "human", type: "progress" }));
  assert.equal((g as never as { vmTicket: Map<string, string> }).vmTicket.get("L"), "lead-1");
});

test("the next listing corrects a ticket guessed wrong", async () => {
  const { agentLook } = await import("./graph.ts");
  const g = new GraphStore(false);
  g.apply(line("regisseur", "t1", { event: "turn.started", at: T(2), vm: "L", ticket: "t-prop", turn: 1 }));
  assert.equal(g.nodes.get("L")!.ticket, "t-prop");
  g.syncTickets([{ ticket: "lead-1", state: "in-flight", agents: [{ role: "lead", vm: "L", status: "active", turns: 0, tokens: 0, in_turn: false, waiting_for_answer: null }] } as never]);
  assert.equal(g.nodes.get("L")!.ticket, "lead-1");
  assert.deepEqual({ ...agentLook(g.nodes.get("L")!), color: undefined }, { doubleOutline: true, tag: "lead", color: undefined });
  g.apply(mime("m1", { at: new Date().toISOString(), from: "lead:L", to: "human", type: "progress" }));
  assert.equal((g as never as { vmTicket: Map<string, string> }).vmTicket.get("L"), "lead-1");
});

test("a replayed node named first by a regisseur event takes its role from a later mime address or turn.ended", () => {
  const { g } = clocked();
  const seen = (id: string, vm: string, extra: Record<string, unknown> = {}) => line("regisseur", id, { event: "turn.started", at: T(1), vm, ...extra });
  g.apply(seen("r1", "aaa"));
  assert.equal(g.nodes.get("aaa")!.role, "worker");
  g.apply(mime("m1", { from: "lead:aaa", to: "human", type: "progress" }));
  assert.equal(g.nodes.get("aaa")!.role, "lead");
  g.apply(seen("r2", "bbb"));
  g.apply(line("regisseur", "r3", { event: "turn.ended", at: T(2), vm: "bbb", role: "lead" }));
  assert.equal(g.nodes.get("bbb")!.role, "lead");
  g.apply(seen("r4", "ccc"));
  g.apply(mime("m2", { from: "worker:ccc", to: "system", type: "progress" }));
  assert.equal(g.nodes.get("ccc")!.role, "worker");
  g.apply(line("regisseur", "r5", { event: "proposer.notified", at: T(2), vm: "ccc", ticket: "t-x", role: "lead" }));
  assert.equal(g.nodes.get("ccc")!.role, "worker");
});

test("a barre refusal without a name says where it was headed", () => {
  const g = new GraphStore(true);
  g.apply(spawn("a", "t-a"));
  g.apply(line("barre", "b1", { at: T(3), vm: "a", dest: "203.0.113.5:443", decision: "refuse", reason: "no rule for this address and port" }));
  assert.equal(g.edges.get("a|barre")!.lastRefusal!.text, "barre refused 203.0.113.5:443: no rule for this address and port");
  g.apply(line("barre", "b2", { at: T(4), vm: "a", name: "evil.example", port: 443, dest: "198.18.0.1:443", decision: "refuse", reason: "x" }));
  assert.equal(g.edges.get("a|barre")!.lastRefusal!.text, "barre refused evil.example:443: x");
});

const dnsLine = (sec: number, type: number, extra: Record<string, unknown> = { decision: "refuse", reason: "name not allowed" }) =>
  ({ at: new Date(Date.UTC(2026, 0, 15, 12, 0, sec)).toISOString(), event: "dns", name: "www.apple.com", type, answer: "NXDOMAIN", vm: "a", ...extra });

test("a refused lookup is a refusal naming the name; its A and AAAA lines are one", () => {
  const g = new GraphStore(true);
  g.apply(spawn("a", "t-a"));
  g.apply(line("barre", "d1", dnsLine(1, 1)));
  g.apply(line("barre", "d2", dnsLine(1, 28)));
  assert.equal(g.edges.get("a|barre")!.lastRefusal!.text, "barre refused www.apple.com: name not allowed");
  assert.equal(g.attention().filter((x) => x.kind === "refused").length, 1);
  assert.equal(isBarreRefusal(dnsLine(1, 1) as never), true);
  // Beyond 2 s it is another lookup.
  g.apply(line("barre", "d3", dnsLine(10, 1)));
  assert.equal(g.attention().filter((x) => x.kind === "refused").length, 2);
});

test("an old-format NXDOMAIN line is a refusal; an allowed lookup stays allowed", () => {
  const old = dnsLine(1, 1, {});
  assert.equal(isBarreRefusal(old as never), true);
  assert.equal(barreReason(old), "name not allowed");
  assert.equal(isBarreRefusal({ at: "x", event: "dns", name: "github.com", type: 1, answer: "198.18.0.1" } as never), false);
  assert.equal(isBarreRefusal({ at: "x", event: "dns", name: "github.com", type: 28, answer: "empty" } as never), false);
  const g = new GraphStore(true);
  g.apply(spawn("a", "t-a"));
  g.apply(line("barre", "d1", dnsLine(1, 1, {})));
  g.apply(line("barre", "d2", dnsLine(1, 28, {})));
  assert.equal(g.attention().filter((x) => x.kind === "refused").length, 1);
  assert.deepEqual(collapseLookups([dnsLine(1, 1), dnsLine(1, 28), dnsLine(1, 1, { decision: "refuse", reason: "other" })]).length, 2);
});

test("a pull request waiting for review is in Needs you after a question, links to the PR, and notes a lead's proposal", () => {
  const g = new GraphStore(false);
  const Q = "01ARZ3NDEKTSV4RRFFQ69G5FAW";
  const R = "01ARZ3NDEKTSV4RRFFQ69G5FAX";
  const pr = "https://github.com/o/r/pull/132";
  const ag = (vm: string, wait: Agent["waiting_for_human"], extra: object = {}) => ({ role: "worker", vm, status: "active", turns: 1, tokens: 1, in_turn: false, waiting_for_human: wait, ...extra });
  g.apply(line("mime", "P1", { id: "P1", at: T(1), from: "lead:L", to: "human", type: "propose-review", outcome: "accepted", refs: [pr, "https://github.com/o/w/blob/HEAD/tickets/t-r.md"], body: {} }));
  g.syncTickets([
    { ticket: "t-r", work: "https://github.com/o/w", state: "review", pull_request: pr, agents: [ag("r", { message: R, type: "ready-for-review" })] },
    { ticket: "t-q", state: "in-flight", agents: [ag("q", { message: Q, type: "question" }, { waiting_for_answer: Q })] },
    { ticket: "t-b", state: "blocked", agents: [ag("b", null, { status: { blocked: { reason: "x" } } })] },
  ]);
  assert.equal(g.nodes.get("r")!.state, "review");
  assert.equal(g.nodes.get("q")!.state, "question");
  const items = g.attention();
  assert.deepEqual(items.map((i) => i.kind), ["question", "review", "blocked"]);
  assert.equal(items[1].pull_request, pr);
  assert.equal(items[1].proposed, true);
  assert.equal(items[0].proposed, undefined);
  assert.deepEqual(g.ordered().map((n) => n.vm), ["q", "r", "b"]);
  // The review arrives: nothing waits.
  g.apply(line("regisseur", "w", { event: "wait.ended", at: T(5), vm: "r", ticket: "t-r", type: "ready-for-review", message: R, why: "review" }));
  assert.equal(g.nodes.get("r")!.state, "waiting");
  assert.deepEqual(g.attention().map((i) => i.kind), ["question", "blocked"]);
  g.apply(line("regisseur", "w2", { event: "wait.started", at: T(6), vm: "r", ticket: "t-r", type: "ready-for-review", message: R }));
  assert.equal(g.nodes.get("r")!.state, "review");
  assert.equal(g.attention()[1].proposed, true);
});

test("parked and woken: the node stays, with `parked` beside its state, and goes back", () => {
  const g = new GraphStore(true);
  g.apply(spawn("a", "t-a"));
  g.apply(line("regisseur", "p", { event: "agent.parked", at: T(1), vm: "a", ticket: "t-a", reason: "review" }));
  const n = g.nodes.get("a")!;
  assert.equal(n.state, "waiting");
  assert.equal(n.parked?.reason, "review");
  assert.equal(g.ticket("t-a")!.agents![0].status, "parked");
  g.apply(line("regisseur", "w", { event: "agent.woken", at: T(2), vm: "a", ticket: "t-a" }));
  assert.equal(g.nodes.get("a")!.state, "waiting");
  assert.equal(g.nodes.get("a")!.parked, undefined);
});

test("the ticket list's parked status sets `parked`, and a later list clears it", () => {
  const g = new GraphStore(false);
  const agent = (o: object): Agent => ({ role: "worker", vm: "a", status: "active", turns: 1, tokens: 1, in_turn: false, ...o }) as Agent;
  g.syncTickets([{ ticket: "t-a", state: "in-flight", agents: [agent({ status: "parked", parked_since: T(1), parked_reason: "in-flight" })] }]);
  assert.equal(g.nodes.get("a")!.state, "waiting");
  assert.equal(g.nodes.get("a")!.parked?.since, Date.parse(T(1)));
  assert.equal(g.ordered().at(-1)!.vm, "a");
  g.syncTickets([{ ticket: "t-a", state: "in-flight", agents: [agent({})] }]);
  assert.equal(g.nodes.get("a")!.parked, undefined);
});

test("a parked agent that waits on the human still needs the human: in attention, ordered with the waits", () => {
  const g = new GraphStore(false);
  const agent = (vm: string, o: object): Agent => ({ role: "worker", vm, status: "parked", turns: 1, tokens: 1, in_turn: false, parked_since: T(1), parked_reason: "review", ...o }) as Agent;
  const R = "01JAAAAAAAAAAAAAAAAAAAAAAA";
  const Q = "01JBBBBBBBBBBBBBBBBBBBBBBB";
  g.syncTickets([
    { ticket: "t-p", state: "in-flight", agents: [agent("p", {})] },
    { ticket: "t-r", state: "review", pull_request: "https://github.com/x/y/pull/1", agents: [agent("r", { waiting_for_human: { message: R, type: "ready-for-review" } })] },
    { ticket: "t-q", state: "blocked", agents: [agent("q", { waiting_for_human: { message: Q, type: "question" } })] },
  ] as never);
  assert.equal(g.nodes.get("r")!.state, "review");
  assert.equal(g.nodes.get("q")!.state, "question");
  assert.ok(g.nodes.get("r")!.parked && g.nodes.get("q")!.parked);
  assert.deepEqual(g.attention().map((i) => i.kind), ["question", "review"]);
  assert.deepEqual(g.ordered().map((n) => n.vm), ["q", "r", "p"]);
});

test("a parked agent whose wake keeps failing is in attention with the error, beside a review wait; it clears when it wakes", () => {
  const g = new GraphStore(false);
  const R = "01JAAAAAAAAAAAAAAAAAAAAAAA";
  const agent = (vm: string, o: object): Agent => ({ role: "worker", vm, status: "parked", turns: 1, tokens: 1, in_turn: false, parked_since: T(1), parked_reason: "in-flight", ...o }) as Agent;
  const wake_failing = { since: T(2), error: "no space left" };
  g.syncTickets([
    { ticket: "t-f", state: "in-flight", agents: [agent("f", { wake_failing })] },
    { ticket: "t-r", state: "review", pull_request: "https://github.com/x/y/pull/1", agents: [agent("r", { wake_failing, waiting_for_human: { message: R, type: "ready-for-review" } })] },
    { ticket: "t-p", state: "in-flight", agents: [agent("p", {})] },
  ] as never);
  const items = g.attention();
  assert.deepEqual(items.map((i) => `${i.kind}:${i.vm}`), ["review:r", "wake-failing:f", "wake-failing:r"]);
  assert.equal(items[1].text, "no space left");
  assert.equal(g.ticket("t-f")!.agents![0].wake_failing?.error, "no space left");
  assert.deepEqual(g.ordered().map((n) => n.vm), ["r", "f", "p"]);
  g.syncTickets([{ ticket: "t-f", state: "in-flight", agents: [agent("f", {})] }] as never);
  assert.equal(g.nodes.get("f")!.wakeFailing, undefined);
  assert.deepEqual(g.attention().map((i) => `${i.kind}:${i.vm}`), ["review:r", "wake-failing:r"]);
});

test("without wake_failing nothing changes: a parked agent is not in attention", () => {
  const g = new GraphStore(false);
  g.syncTickets([{ ticket: "t-p", state: "in-flight", agents: [{ role: "worker", vm: "p", status: "parked", turns: 1, tokens: 1, in_turn: false, parked_since: T(1), parked_reason: "in-flight" }] }] as never);
  assert.deepEqual(g.attention(), []);
});

test("the events agent.wake-failing and agent.woken set and clear wakeFailing", () => {
  const g = new GraphStore(false);
  g.syncTickets([{ ticket: "t-a", state: "in-flight", agents: [{ role: "worker", vm: "a", status: "parked", turns: 1, tokens: 1, in_turn: false }] }] as never);
  g.apply(line("regisseur", "f", { event: "agent.wake-failing", at: T(3), vm: "a", ticket: "t-a", error: "boom", retry_seconds: 300 }));
  assert.equal(g.nodes.get("a")!.wakeFailing?.error, "boom");
  g.apply(line("regisseur", "w", { event: "agent.woken", at: T(4), vm: "a", ticket: "t-a", failing_since: T(3) }));
  assert.equal(g.nodes.get("a")!.wakeFailing, undefined);
});

test("a parked node whose wake keeps failing says so and is not drawn quiet, with or without a wait", async () => {
  const { nodeWord, quiet } = await import("./graphDraw.ts");
  const g = new GraphStore(false);
  const R = "01JAAAAAAAAAAAAAAAAAAAAAAA";
  const base = { role: "worker", status: "parked", turns: 1, tokens: 1, in_turn: false, parked_since: T(1), parked_reason: "in-flight" };
  const wake_failing = { since: T(2), error: "boom" };
  g.syncTickets([
    { ticket: "t-q", state: "in-flight", agents: [{ ...base, vm: "q" }] },
    { ticket: "t-f", state: "in-flight", agents: [{ ...base, vm: "f", wake_failing }] },
    { ticket: "t-r", state: "review", pull_request: "https://github.com/x/y/pull/1", agents: [{ ...base, vm: "r", wake_failing, waiting_for_human: { message: R, type: "ready-for-review" } }] },
  ] as never);
  const now = Date.now();
  const [q, f, r] = ["q", "f", "r"].map((v) => g.nodes.get(v)!);
  assert.equal(nodeWord(q, now), "◌ parked");
  assert.equal(quiet(q), true);
  assert.equal(nodeWord(f, now), "parked · can't wake");
  assert.equal(quiet(f), false);
  assert.equal(nodeWord(r, now), "? review · parked · can't wake");
  assert.equal(quiet(r), false);
});

test("an edge counts what went through and what was refused apart, over the window", () => {
  const g = new GraphStore(true);
  g.apply(spawn("a", "t-a"));
  for (let i = 0; i < 11; i++) g.apply(line("barre", `ok${i}`, { at: T(1), vm: "a", name: "ok.example", port: 443, decision: "allow" }));
  g.apply(line("barre", "no", { at: T(2), vm: "a", name: "evil.example", port: 443, decision: "deny" }));
  const e = g.edges.get(edgeId("a", "barre"))!;
  const now = Date.parse(T(3));
  assert.deepEqual(g.counts(e, now), { passed: 11, refused: 1 });
  assert.equal(g.count(e, now), 12);
  const c = g.counts(e, now);
  assert.deepEqual(edgeParts(c.passed, c.refused, g.marked(e.lastRefusal, now)), { passed: "11", refused: " · ✕1", allRefused: false });
  // The refusal leaves the window (10 min) after the others: 11 remain, none refused.
  assert.deepEqual(g.counts(e, Date.parse(T(2)) + 10 * 60_000 + 1), { passed: 0, refused: 0 });
  assert.deepEqual(g.counts(e, Date.parse(T(1)) + 10 * 60_000 + 1), { passed: 0, refused: 1 });
});

test("an edge label: no refusals, some, all", () => {
  assert.deepEqual(edgeParts(12, 0, false), { passed: "12", refused: "", allRefused: false });
  assert.deepEqual(edgeParts(11, 1, true), { passed: "11", refused: " · ✕1", allRefused: false });
  assert.deepEqual(edgeParts(0, 3, true), { passed: "0", refused: " · ✕3", allRefused: true });
  // The refused count goes with the mark.
  assert.deepEqual(edgeParts(5, 2, false), { passed: "5", refused: "", allRefused: false });
});

test("Recent: only milestones count, newest first, at most 8, up to the moment watched", () => {
  const g = new GraphStore(true);
  const ev = (event: string, min: number, extra: Record<string, unknown> = {}) => g.apply(line("regisseur", `${event}${min}${JSON.stringify(extra)}`, { event, at: T(min), ticket: "t-a", vm: "a", ...extra }));
  g.apply(spawn("a", "t-a", 0));
  ev("ticket.state", 1, { from: "draft", to: "queued" });
  ev("turn.started", 2, { turn: 1 });
  ev("turn.ended", 3, { turn: 1, tokens: 5 });
  ev("ticket.state", 4, { from: "queued", to: "draft" });
  g.apply(line("mime", "m1", { id: "m1", type: "progress", from: "worker:a", to: "human", at: T(5), body: { text: "x" } }));
  g.apply(line("barre", "b1", { id: "b1", vm: "a", name: "x.test", port: 443, decision: "allow", at: T(6) }));
  ev("ticket.state", 7, { from: "in-flight", to: "review" });
  ev("agent.parked", 8, { reason: "idle" });
  ev("agent.woken", 9);
  const now = Date.parse(T(10));
  assert.deepEqual(g.recent(now).map((m) => m.what), ["woken", "parked · idle", "in-flight → review", "draft → queued"]);
  g.setTime(Date.parse(T(7)));
  assert.deepEqual(g.recent(now).map((m) => m.what), ["in-flight → review", "draft → queued"], "up to the moment watched");
  g.watched = undefined;
  for (let i = 0; i < 12; i++) ev("ticket.state", 20 + i, { to: i % 2 ? "in-flight" : "review" });
  const r = g.recent(Date.parse(T(40)));
  assert.equal(r.length, 8);
  assert.equal(r[0].at, Date.parse(T(31)));
  assert.equal(g.recent(Date.parse(T(40)) + 2 * 86_400_000).length, 0, "nothing in the last day");
});

test("Recent: milestones map to the rail's meanings and use the Timeline's words", () => {
  const g = new GraphStore(true);
  const st = (min: number, to: string, extra: Record<string, unknown> = {}) => g.apply(line("regisseur", `s${min}`, { event: "ticket.state", at: T(min), ticket: `t${min}`, from: "in-flight", to, ...extra }));
  st(1, "blocked", { why: "no budget" });
  st(2, "review");
  st(3, "merged");
  st(4, "done");
  st(5, "queued");
  g.apply(line("regisseur", "p", { event: "agent.parked", at: T(6), vm: "v", ticket: "t6" }));
  const r = g.recent(Date.parse(T(10)));
  assert.deepEqual(r.map((m) => m.meaning), ["quiet", "quiet", "told", "told", "question", "blocked"]);
  assert.deepEqual(r.map((m) => m.what).slice(1), ["in-flight → queued", "in-flight → done", "in-flight → merged", "in-flight → review", "in-flight → blocked"]);
  assert.equal(r[5].detail, "no budget");
});

test("Recent: a lead starts and closes", () => {
  const g = new GraphStore(true);
  g.apply(line("regisseur", "s", { event: "agent.spawned", at: T(0), vm: "l", ticket: "t-l", role: "lead" }));
  g.apply(line("regisseur", "r", { event: "agent.removed", at: T(1), vm: "l", ticket: "t-l" }));
  g.apply(spawn("w", "t-w", 2));
  g.apply(line("regisseur", "r2", { event: "agent.removed", at: T(3), vm: "w", ticket: "t-w" }));
  assert.deepEqual(g.recent(Date.parse(T(5))).map((m) => m.what), ["agent removed", "lead started"]);
});

test("a lead is drawn by what its role delivers: a messages role named coordinator is a lead, a pull-request role named lead isn't", async () => {
  const { agentLook, isLeadRole } = await import("./graph.ts");
  const g = new GraphStore(true);
  g.apply(line("regisseur", "c1", { event: "agent.spawned", at: T(0), vm: "C", ticket: "coord-1", role: "coordinator" }));
  g.apply(line("regisseur", "c2", { event: "agent.spawned", at: T(0), vm: "B", ticket: "b-1", role: "lead" }));
  const choices = { roles: [{ role: "coordinator", delivers: "messages" }, { role: "lead", delivers: "pull-request" }] };
  g.setChoices(choices);
  assert.deepEqual({ ...g.look(g.nodes.get("C")!), color: 0 }, { doubleOutline: true, tag: "coordinator", color: 0 });
  assert.deepEqual({ ...g.look(g.nodes.get("B")!), color: 0 }, { doubleOutline: false, color: 0 });
  assert.deepEqual({ ...agentLook({ role: "coordinator" }, choices), color: 0 }, { doubleOutline: true, tag: "coordinator", color: 0 });
  // Until the roles are known, the conventional name stands in.
  assert.equal(isLeadRole("lead"), true);
  assert.equal(isLeadRole("coordinator"), false);
  // Two roles that deliver messages are both leads, each tagged with its own name.
  const two = { roles: [{ role: "a", delivers: "messages" }, { role: "b", delivers: "messages" }] };
  assert.equal(agentLook({ role: "a" }, two).tag, "a");
  assert.equal(agentLook({ role: "b" }, two).tag, "b");
});

test("a node's look has its role's colour: the instance's pick, else from its name; stable", async () => {
  const { agentLook } = await import("./graph.ts");
  const { roles, defaultRoleColor } = await import("./style/tokens.ts");
  assert.equal(agentLook({ role: "worker" }).color, roles[defaultRoleColor("worker")]);
  assert.equal(agentLook({ role: "worker" }).color, agentLook({ role: "worker" }).color);
  assert.equal(agentLook({ role: "worker" }, { roles: [{ role: "worker", color: "clay" }] }).color, roles.clay);
});
