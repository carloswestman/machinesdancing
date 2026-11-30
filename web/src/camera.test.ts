import assert from "node:assert/strict";
import { test } from "node:test";
import { generateDay } from "../scripts/generate-day.ts";
import { Camera, FIT_MIN, MAX_ZOOM, MIN_ZOOM, NAME_ZOOM, FULL_ZOOM, bounds, clampCam, detailAt, fitTarget, focusPoint, hidden, reveal, toScreen, toWorld, zoomAt } from "./camera.ts";
import { GraphStore, hit, agentRect, centre } from "./graph.ts";
import { drawGraph, drawMotion, MIN_FONT, PULSE } from "./graphDraw.ts";
import type { ReplayLine } from "./replay.ts";

const line = (source: ReplayLine["source"], id: string, event: Record<string, unknown>): ReplayLine => ({ source, id, event });
const T = (min: number) => new Date(Date.UTC(2026, 0, 15, 12, min)).toISOString();
const spawn = (vm: string, ticket: string, min = 0) => line("regisseur", `r${vm}`, { event: "agent.spawned", at: T(min), vm, ticket, role: "worker" });
const many = (n: number) => {
  const g = new GraphStore(true);
  for (let i = 0; i < n; i++) g.apply(spawn(`vm${i}`, `t-${i}`));
  return g;
};
const V = { w: 760, h: 480 };

test("the camera's maths: a point goes to the screen and back; a zoom keeps the point under the pointer still", () => {
  const c = { x: 30, y: 12, k: 0.5 };
  const s = toScreen(c, 130, 112);
  assert.deepEqual(s, { x: 50, y: 50 });
  assert.deepEqual(toWorld(c, s.x, s.y), { x: 130, y: 112 });
  const z = zoomAt(c, 1.5, 200, 100);
  const before = toWorld(c, 200, 100);
  const after = toWorld(z, 200, 100);
  assert.ok(Math.abs(before.x - after.x) < 1e-9 && Math.abs(before.y - after.y) < 1e-9);
  // Zoom is bounded.
  assert.equal(zoomAt(c, 99, 0, 0).k, MAX_ZOOM);
  assert.equal(zoomAt(c, 0.0001, 0, 0).k, MIN_ZOOM);
});

test("zoomed all the way out, 140 tickets fit the frame, even in one narrow column", () => {
  for (const [w, h] of [[760, 480], [376, 420], [1200, 760]]) {
    const g = new GraphStore(true);
    g.setView(w, h);
    for (let i = 0; i < 140; i++) g.apply(spawn(`vm${i}`, `t-${i}`));
    const b = bounds(g);
    assert.ok(Math.min((w - 20) / b.w, (h - 20) / b.h) >= MIN_ZOOM, `${w}x${h}`);
  }
});

test("the frame is the window's: what the agents are doesn't change its size", () => {
  const g = new GraphStore(true);
  g.setView(800, 500);
  const v = { ...g.view };
  for (let i = 0; i < 60; i++) g.apply(spawn(`vm${i}`, `t-${i}`));
  assert.deepEqual(g.view, v);
  // A node keeps its place as others come and go.
  const at = { ...g.nodes.get("vm3")! };
  g.apply(line("regisseur", "x", { event: "agent.removed", at: T(1), vm: "vm1", ticket: "t-1" }));
  assert.deepEqual([g.nodes.get("vm3")!.x, g.nodes.get("vm3")!.y], [at.x, at.y]);
});

test("Fit: all of it at up to 100%, the top of it first when it is more than the frame holds", () => {
  const few = many(3);
  few.setView(V.w, V.h);
  const f = fitTarget(few, V);
  assert.equal(f.k, 1);
  const lots = many(140);
  lots.setView(V.w, V.h);
  const t = fitTarget(lots, V);
  assert.equal(t.k, FIT_MIN);
  assert.ok(t.y <= bounds(lots).y, "the top of the content is at the top of the frame");
  // Following, the stretch around where things happen.
  const around = fitTarget(lots, V, { x: 300, y: 2000 });
  assert.ok(around.y > t.y);
});

test("agents that need the human are placed first in the page's first list", () => {
  const g = new GraphStore(false);
  const a = (vm: string, extra: Record<string, unknown> = {}) => ({ role: "worker", vm, status: "active", turns: 0, tokens: 0, in_turn: false, waiting_for_answer: null, ...extra });
  g.syncTickets([
    { ticket: "t-1", state: "active", agents: [a("v1")] },
    { ticket: "t-2", state: "active", agents: [a("v2")] },
    { ticket: "t-3", state: "active", agents: [a("v3", { waiting_for_answer: "01ARZ3NDEKTSV4RRFFQ69G5FAW" })] },
  ] as never);
  assert.equal(g.nodes.get("v3")!.slot, 0);
  // A place is kept afterwards, whatever happens to the others.
  g.syncTickets([{ ticket: "t-1", state: "active", agents: [a("v1", { waiting_for_answer: "01ARZ3NDEKTSV4RRFFQ69G5FAX" })] }, { ticket: "t-3", state: "active", agents: [a("v3")] }] as never);
  assert.equal(g.nodes.get("v3")!.slot, 0);
});

test("edge markers count what the frame doesn't show, by side, and name the one that needs the human first", () => {
  const g = many(40);
  g.setView(V.w, V.h);
  const c = { x: 0, y: 0, k: 1 };
  const h = hidden(g, c, V);
  assert.ok(h.below.count > 0);
  assert.equal(h.above.count, 0);
  // The last agent asks a question: it is the one the marker goes to.
  g.apply(line("mime", "01ARZ3NDEKTSV4RRFFQ69G5FAW", { id: "01ARZ3NDEKTSV4RRFFQ69G5FAW", at: T(2), from: "worker:vm39", to: "human", type: "question", outcome: "accepted", body: { text: "?" } }));
  g.apply(line("regisseur", "e", { event: "turn.ended", at: T(3), vm: "vm39", ticket: "t-39", turn: 1, asked: "01ARZ3NDEKTSV4RRFFQ69G5FAW" }));
  assert.equal(hidden(g, c, V).below.first?.vm, "vm39");
  // Everything fitted: nothing is hidden.
  const f = fitTarget(many(3), V);
  assert.equal(hidden(many(3), f, V).below.count, 0);
});

test("a camera eases (and jumps without motion); a human's move turns Follow off and stays", () => {
  const cam = new Camera();
  const to = { x: 100, y: 50, k: 1 };
  cam.ease(to, 0, true, 600);
  assert.ok(cam.moving);
  cam.step(300, V);
  assert.ok(cam.c.x > 0 && cam.c.x < 100);
  cam.step(700, V);
  assert.deepEqual(cam.c, to);
  assert.equal(cam.moving, false);
  const jump = new Camera();
  jump.ease(to, 0, false);
  assert.deepEqual(jump.c, to);
  assert.equal(jump.moving, false);
  // Follow is the page's default (on in a replay) until the human moves the camera.
  const g = many(5);
  assert.equal(cam.follows(true), true);
  assert.equal(cam.follows(false), false);
  cam.human({ x: 5, y: 5, k: 1.2 }, bounds(g), V);
  assert.equal(cam.mode, "free");
  assert.equal(cam.follows(true), false);
  cam.reset();
  assert.equal(cam.follows(true), true);
});

test("a camera can't lose the content altogether", () => {
  const g = many(5);
  const c = clampCam({ x: 99999, y: -99999, k: 1 }, bounds(g), V);
  assert.ok(c.x < bounds(g).x + bounds(g).w);
  assert.ok(c.y + V.h > bounds(g).y);
});

test("detail follows zoom: a dot, its name, the whole node", () => {
  assert.equal(detailAt(NAME_ZOOM - 0.01), "dot");
  assert.equal(detailAt(NAME_ZOOM), "name");
  assert.equal(detailAt(FULL_ZOOM - 0.01), "name");
  assert.equal(detailAt(FULL_ZOOM), "full");
  assert.equal(detailAt(1), "full");
  assert.equal(detailAt(FIT_MIN), "name", "Fit shows names, not dots");
});

test("hit-testing follows the camera, and a dot is a target a thumb can hit", () => {
  const g = many(6);
  const n = g.nodes.get("vm2")!;
  const c = centre(agentRect(n));
  for (const k of [0.2, 0.7, 1, 1.8]) {
    g.camera.c = { x: c.x - 300 / k, y: c.y - 200 / k, k };
    const w = toWorld(g.camera.c, 300, 200);
    assert.deepEqual(hit(g, w.x, w.y, 6, k), { node: n.id, ticket: "t-2" }, `zoom ${k}`);
  }
  // At 20%, 8 pixels off a dot's centre is still on it; at 100% it is off the box.
  g.camera.c = { x: c.x - 300 / 0.2, y: c.y - 200 / 0.2, k: 0.2 };
  const w = toWorld(g.camera.c, 308, 200);
  assert.equal((hit(g, w.x, w.y, 6, 0.2) as { node: string }).node, n.id);
});

// A context that records the text and its sizes.
function texts() {
  const fonts: string[] = [];
  const said: { text: string; font: string }[] = [];
  let font = "";
  const ctx = new Proxy({}, {
    get: (_t, k: string) => (k === "measureText" ? (s: string) => ({ width: s.length * 6 }) : k === "fillText" ? (t: string) => said.push({ text: t, font }) : () => {}),
    set: (_t, k: string, v: string) => (k === "font" && ((font = v), fonts.push(v)), true),
  });
  return { ctx: ctx as unknown as CanvasRenderingContext2D, fonts, said };
}
(globalThis as { Path2D?: unknown }).Path2D ??= class { moveTo() {} lineTo() {} arc() {} };

test("text is drawn at its size at every zoom: never under the least size, so it is crisp and not a stretched bitmap", () => {
  const g = many(8);
  g.apply(line("regisseur", "b", { event: "agent.blocked", at: T(1), vm: "vm1", ticket: "t-1", reason: "x" }));
  for (const k of [MIN_ZOOM, 0.2, 0.49, 0.5, 0.8, 0.95, 1, 1.5, 2]) {
    g.camera.c = { x: 0, y: 0, k };
    const { ctx, fonts, said } = texts();
    drawGraph(ctx, g, undefined, undefined, g.now(), 2, 0, false);
    for (const f of fonts) assert.ok(Number.parseFloat(/(\d+(\.\d+)?)px/.exec(f)![1]) >= MIN_FONT, `${f} at ${k}`);
    const names = said.filter((s) => s.text.startsWith("t-")).length;
    if (k < NAME_ZOOM) assert.equal(names, 0, `a dot has no name at ${k}`);
    else assert.ok(names > 0, `names at ${k}`);
    // What needs you is marked by its glyph even as a dot.
    assert.ok(said.some((s) => s.text === "■") || k >= NAME_ZOOM, `glyph at ${k}`);
    const full = said.some((s) => s.text.includes("waiting"));
    assert.equal(full, k >= FULL_ZOOM, `the whole node at ${k}`);
  }
});

test("a need pulses on the layer over the scene, a question more than a block, a block more than a refusal; not without motion", () => {
  assert.ok(PULSE.question.strength > PULSE.blocked.strength && PULSE.blocked.strength > PULSE.refused.strength);
  assert.ok(PULSE.question.period < PULSE.blocked.period && PULSE.blocked.period < PULSE.refused.period);
  const g = many(3);
  g.apply(line("regisseur", "b", { event: "agent.blocked", at: T(1), vm: "vm1", ticket: "t-1", reason: "x" }));
  const { ctx } = texts();
  assert.equal(drawMotion(ctx, g, 1000, 760, 480).pulsing, true);
  g.apply(line("regisseur", "u", { event: "turn.started", at: T(2), vm: "vm1", ticket: "t-1", turn: 1 }));
  assert.equal(drawMotion(texts().ctx, g, 1000, 760, 480).pulsing, false);
});

test("reveal: the camera moves the least that brings a node whole into view", () => {
  const g = many(40);
  const n = g.nodes.get("vm39")!;
  const c = reveal({ x: 0, y: 0, k: 1 }, agentRect(n), V);
  const s = toScreen(c, n.x, n.y);
  assert.ok(s.y >= 0 && s.y + 46 <= V.h && s.x >= 0 && s.x + 132 <= V.w);
});

test("Follow looks at the agents the latest lines name", () => {
  const g = many(4);
  g.apply(line("mime", "m1", { at: T(5), from: "worker:vm3", to: "system", type: "progress", outcome: "accepted", body: {} }));
  const f = focusPoint(g)!;
  assert.ok(f.x > 0 && f.y > 0);
});

test("the generated day at 140 tickets keeps the frame the same size throughout", () => {
  const g = new GraphStore(true);
  g.setView(900, 520);
  for (const l of generateDay({ tickets: 140 }) as ReplayLine[]) g.apply(l);
  assert.deepEqual(g.view, { w: 900, h: 520 });
});
