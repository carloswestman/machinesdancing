// The graph's drawing, as plain functions of a canvas context: no DOM, so it is tested with a
// context that records its calls. Text that agents wrote (ticket ids, VM ids) is drawn as text and
// nothing else: a canvas has no markup.
//
// Light on the machine: the glows are drawn once into small sprites (a blur costs far more than
// a copy), text is measured once per string, and the edges are drawn a style at a time.

import { accents, lines as lineColours, surfaces, text } from "./style/tokens.ts";
import { formatWait } from "./model.ts";
import { FADE_MS, FLIGHT_MS, HEAT_HALF_MS, HUB_H, HUB_W, NODE_H, NODE_W, REFUSAL_WINDOW_MS, REFUSED_AT, STATE_WORD, TRANSITION_MS, agentRect, edgeEnds, hubRect, type AgentState, type GraphStore, type Hub, type Selection } from "./graph.ts";

const MONO = 'ui-monospace, SFMono-Regular, Menlo, Consolas, monospace';
const SANS = 'system-ui, -apple-system, "Segoe UI", Roboto, sans-serif';
/** No text on the canvas is smaller than this (CSS pixels). */
export const MIN_FONT = 11;

const stateColour = { question: accents.human, blocked: accents.blocked, turn: accents.active, waiting: text.muted, gone: text.muted } as const;
const fill = { question: "#4a3510", blocked: "#2a1d44", turn: "#0f3342", waiting: surfaces.panel, gone: surfaces.panel } as const;
const glow: Partial<Record<AgentState, { blur: number }>> = { question: { blur: 26 }, blocked: { blur: 10 }, turn: { blur: 6 } };

type Ctx = CanvasRenderingContext2D;
type Box = { x: number; y: number; w: number; h: number };

/** The outline of a node's shape: the shape alone says its state. */
function shape(ctx: Ctx, state: AgentState, r: Box) {
  const { x, y, w, h } = r;
  ctx.beginPath();
  switch (state) {
    case "turn": // a pill
      ctx.roundRect(x, y, w, h, h / 2);
      break;
    case "blocked": {
      // a chamfered block
      const c = 10;
      ctx.moveTo(x + c, y);
      ctx.lineTo(x + w - c, y);
      ctx.lineTo(x + w, y + c);
      ctx.lineTo(x + w, y + h - c);
      ctx.lineTo(x + w - c, y + h);
      ctx.lineTo(x + c, y + h);
      ctx.lineTo(x, y + h - c);
      ctx.lineTo(x, y + c);
      ctx.closePath();
      break;
    }
    case "question": {
      // a hexagon, pointing at the human
      const c = 14;
      ctx.moveTo(x + c, y);
      ctx.lineTo(x + w - c, y);
      ctx.lineTo(x + w, y + h / 2);
      ctx.lineTo(x + w - c, y + h);
      ctx.lineTo(x + c, y + h);
      ctx.lineTo(x, y + h / 2);
      ctx.closePath();
      break;
    }
    default: // waiting, gone: a plain box
      ctx.roundRect(x, y, w, h, 4);
  }
}

// Text, measured once: a width by font and string, a clipped string by font, string and room.
const widths = new Map<string, number>();
const clipped = new Map<string, string>();
function width(ctx: Ctx, font: string, s: string): number {
  const k = `${font}|${s}`;
  let w = widths.get(k);
  if (w === undefined) {
    if (widths.size > 5000) widths.clear();
    w = ctx.measureText(s).width;
    widths.set(k, w);
  }
  return w;
}
/** Sets the font, then the string cut with … to fit `max`; the whole string when it fits. */
function fit(ctx: Ctx, font: string, s: string, max: number): string {
  ctx.font = font;
  const k = `${font}|${max}|${s}`;
  let t = clipped.get(k);
  if (t === undefined) {
    t = s;
    if (width(ctx, font, s) > max) {
      while (t.length > 1 && width(ctx, font, t + "…") > max) t = t.slice(0, -1);
      t += "…";
    }
    if (clipped.size > 5000) clipped.clear();
    clipped.set(k, t);
  }
  return t;
}

// The glow of a state, drawn once as a sprite and copied under every node of that state.
const PAD = 34;
const sprites = new Map<string, unknown>();
function sprite(state: AgentState, res: number): { canvas: unknown; pad: number } | undefined {
  const g = glow[state];
  if (!g || (typeof OffscreenCanvas === "undefined" && typeof document === "undefined")) return undefined;
  const key = `${state}|${res}`;
  let c = sprites.get(key);
  if (!c) {
    const w = Math.ceil((NODE_W + 2 * PAD) * res);
    const h = Math.ceil((NODE_H + 2 * PAD) * res);
    const cv = typeof OffscreenCanvas !== "undefined" ? new OffscreenCanvas(w, h) : Object.assign(document.createElement("canvas"), { width: w, height: h });
    const sctx = cv.getContext("2d") as Ctx;
    sctx.scale(res, res);
    sctx.shadowColor = stateColour[state];
    sctx.shadowBlur = g.blur;
    shape(sctx, state, { x: PAD, y: PAD, w: NODE_W, h: NODE_H });
    sctx.fillStyle = stateColour[state];
    sctx.fill();
    c = cv;
    sprites.set(key, c);
  }
  return { canvas: c, pad: PAD };
}

/**
 * Draws the glow sprites ahead of the first draw, one per task (a blur is the dearest thing the
 * first frame does), so the first frame doesn't have to. Returns a stop.
 */
export function warmSprites(res: number): () => void {
  const todo = (Object.keys(glow) as AgentState[]).filter((st) => !sprites.has(`${st}|${res}`));
  let stopped = false;
  let t: ReturnType<typeof setTimeout> | undefined;
  const next = () => {
    t = undefined;
    const st = todo.shift();
    if (stopped || !st) return;
    sprite(st, res);
    t = setTimeout(next, 0);
  };
  t = setTimeout(next, 0);
  return () => {
    stopped = true;
    if (t !== undefined) clearTimeout(t);
  };
}

/** A node's body in one state: its light, its shape, its fill and its outline. `alpha` is for a transition. */
function body(ctx: Ctx, state: AgentState, r: Box, res: number, flat: boolean, alpha: number) {
  if (alpha <= 0) return;
  ctx.globalAlpha = alpha;
  const sp = flat ? undefined : sprite(state, res);
  if (sp) (ctx as unknown as { drawImage(i: unknown, x: number, y: number, w: number, h: number): void }).drawImage(sp.canvas, r.x - sp.pad, r.y - sp.pad, NODE_W + 2 * sp.pad, NODE_H + 2 * sp.pad);
  shape(ctx, state, r);
  ctx.fillStyle = fill[state];
  ctx.fill();
  ctx.lineWidth = state === "question" ? 3 : state === "blocked" ? 2.5 : 1.5;
  ctx.setLineDash(state === "gone" ? [4, 3] : []);
  ctx.strokeStyle = stateColour[state];
  ctx.stroke();
  ctx.setLineDash([]);
  ctx.globalAlpha = 1;
}

const lerp = (a: number, b: number, t: number) => a + (b - a) * t;

/**
 * Where a message is on an edge, `f` (0 to 1) of the way from its sender to its recipient, along
 * the part of the line that is seen: from the border of one box to the border of the other, so a
 * dot never sits on a node's text.
 */
function along(a: { x: number; y: number }, b: { x: number; y: number }, out: boolean, f: number) {
  const dx = b.x - a.x;
  const dy = b.y - a.y;
  const leave = (hw: number, hh: number) => Math.min(dx === 0 ? Infinity : hw / Math.abs(dx), dy === 0 ? Infinity : hh / Math.abs(dy), 0.5);
  const ta = leave(NODE_W / 2 + 2, NODE_H / 2 + 2);
  const tb = 1 - leave(HUB_W / 2 + 2, HUB_H / 2 + 2);
  const [s0, s1] = out ? [ta, tb] : [tb, ta];
  const t = lerp(s0, s1, f);
  return { x: lerp(a.x, b.x, t), y: lerp(a.y, b.y, t) };
}

/**
 * `res`: device pixels per CSS pixel, for the sprites. `clock`: the motion clock (ms), the graph's
 * `clock()`. `flat`: no glow of any kind. Motion is drawn only when `g.animate`. Returns whether
 * something is still moving, so the caller knows to draw the next frame.
 */
export function drawGraph(ctx: Ctx, g: GraphStore, sel: Selection | undefined, focus: Selection | undefined, now: number, res = 1, clock = 0, flat = false): void {
  const motion = g.animate && !flat;
  const refusedFlying = new Set<string>();
  for (const f of g.flights) if (f.stopAt !== undefined && clock - f.start < FLIGHT_MS * f.stopAt) refusedFlying.add(f.edge);
  const selEdge = sel && "edge" in sel ? sel.edge : undefined;
  ctx.textBaseline = "middle";
  // Edges, a style at a time: faint when quiet, heavier with traffic, red where something was refused.
  type Style = { stroke: string; w: number; dash: number[]; path: [number, number, number, number][] };
  const styles = new Map<string, Style>();
  const labels: { x: number; y: number; label: string; refused: boolean }[] = [];
  const marks: { x: number; y: number }[] = [];
  // The glow of an edge follows its recent traffic: three levels, a stroke each.
  const heated: [number, number, number, number][][] = [[], [], []];
  for (const e of g.edges.values()) {
    const ends = edgeEnds(g, e);
    if (!ends) continue;
    if (motion && e.heat > 0) {
      const h = e.heat * 0.5 ** ((clock - e.heatAt) / HEAT_HALF_MS);
      if (h >= 0.3) {
        heated[h < 1 ? 0 : h < 2.5 ? 1 : 2].push([ends.a.x, ends.a.y, ends.b.x, ends.b.y]);
      }
    }
    const n = g.count(e, now);
    const refused = g.marked(e.lastRefusal, now);
    const stroke = e.id === selEdge ? accents.active : refused ? accents.refused : n > 0 ? "#5d718c" : lineColours.line;
    const w = e.id === selEdge ? 3 : 1 + Math.min(2.5, Math.log2(n + 1) * 0.6);
    const key = `${stroke}|${w.toFixed(1)}|${e.hub === "barre"}`;
    let st = styles.get(key);
    if (!st) styles.set(key, (st = { stroke, w, dash: e.hub === "barre" ? [4, 4] : [], path: [] }));
    st.path.push([ends.a.x, ends.a.y, ends.b.x, ends.b.y]);
    if (refused && e.lastRefusal?.dir && !refusedFlying.has(e.id)) marks.push(along(ends.a, ends.b, e.lastRefusal.dir === "out", REFUSED_AT));
    if (n > 0 || refused) {
      const t = e.hub === "system" ? 0.3 : 0.42;
      labels.push({ x: ends.a.x + (ends.b.x - ends.a.x) * t, y: ends.a.y + (ends.b.y - ends.a.y) * t, label: `${refused ? "✕ " : ""}${n}`, refused });
    }
  }
  heated.forEach((path, i) => {
    if (!path.length) return;
    ctx.beginPath();
    for (const [x1, y1, x2, y2] of path) {
      ctx.moveTo(x1, y1);
      ctx.lineTo(x2, y2);
    }
    ctx.lineWidth = 5 + i * 2;
    ctx.globalAlpha = 0.12 + i * 0.09;
    ctx.strokeStyle = accents.active;
    ctx.stroke();
  });
  ctx.globalAlpha = 1;
  for (const st of styles.values()) {
    ctx.beginPath();
    for (const [x1, y1, x2, y2] of st.path) {
      ctx.moveTo(x1, y1);
      ctx.lineTo(x2, y2);
    }
    ctx.lineWidth = st.w;
    ctx.strokeStyle = st.stroke;
    ctx.setLineDash(st.dash);
    ctx.stroke();
  }
  ctx.setLineDash([]);
  // Where a refused message stopped: its ✕, for as long as the mark lasts.
  if (marks.length) {
    ctx.font = `700 ${MIN_FONT}px ${SANS}`;
    ctx.textAlign = "center";
    for (const m of marks) {
      ctx.fillStyle = accents.refused;
      ctx.beginPath();
      ctx.arc(m.x, m.y, 8, 0, Math.PI * 2);
      ctx.fill();
      ctx.fillStyle = surfaces.void;
      ctx.fillText("✕", m.x, m.y + 0.5);
    }
  }
  // The counts and the refusals' marks, over the lines.
  const LABEL = `${MIN_FONT}px ${MONO}`;
  ctx.font = LABEL;
  ctx.textAlign = "center";
  ctx.lineWidth = 1;
  for (const l of labels) {
    const w = width(ctx, LABEL, l.label) + 10;
    ctx.fillStyle = surfaces.raised;
    ctx.strokeStyle = l.refused ? accents.refused : lineColours.line;
    ctx.beginPath();
    ctx.roundRect(l.x - w / 2, l.y - 9, w, 18, 9);
    ctx.fill();
    ctx.stroke();
    ctx.fillStyle = l.refused ? accents.refused : text.fg;
    ctx.fillText(l.label, l.x, l.y);
  }
  // Hubs.
  for (const h of ["human", "system", "barre"] as Hub[]) {
    const r = hubRect(g, h);
    const on = sel && "node" in sel && sel.node === h;
    ctx.fillStyle = surfaces.panel;
    ctx.strokeStyle = on ? accents.active : "#5d718c";
    ctx.lineWidth = on ? 3 : 1.5;
    ctx.beginPath();
    if (h === "barre") ctx.roundRect(r.x, r.y, r.w, r.h, [0, 0, 14, 14]);
    else ctx.roundRect(r.x, r.y, r.w, r.h, 4);
    ctx.fill();
    ctx.stroke();
    ctx.fillStyle = text.fg;
    ctx.font = `600 12px ${SANS}`;
    ctx.fillText(h, r.x + HUB_W / 2, r.y + HUB_H / 2 - (h === "barre" ? 7 : 0));
    if (h === "barre") {
      ctx.font = `${MIN_FONT}px ${SANS}`;
      ctx.fillStyle = text.muted;
      ctx.fillText("egress", r.x + HUB_W / 2, r.y + HUB_H / 2 + 9);
    }
  }
  // Agents: shape, light and a glyph with a word.
  const NAME = `12px ${MONO}`;
  const WORD = `600 ${MIN_FONT}px ${SANS}`;
  for (const n of g.nodes.values()) {
    const r = agentRect(n);
    const c = stateColour[n.state];
    const selected = sel && "node" in sel && sel.node === n.id;
    body(ctx, n.state, r, res, flat, 1);
    if (selected) {
      ctx.lineWidth = 2;
      ctx.strokeStyle = text.fg;
      ctx.strokeRect(r.x - 4, r.y - 4, r.w + 8, r.h + 8);
    }
    ctx.textAlign = "center";
    ctx.fillStyle = text.fg;
    const room = NODE_W - 24;
    // A node whose ticket isn't known is named by its VM (so two can be told apart), with "ticket unknown" under it.
    const unknown = !n.ticket;
    ctx.fillText(fit(ctx, NAME, n.ticket || n.vm, room), r.x + NODE_W / 2, r.y + (unknown ? 11 : 16));
    if (unknown) {
      ctx.fillStyle = text.muted;
      ctx.fillText(fit(ctx, WORD, "ticket unknown", room), r.x + NODE_W / 2, r.y + 24);
    }
    const word = n.state === "question" && n.question?.at !== undefined ? `? ${formatWait(Math.max(0, now - n.question.at))}` : `${STATE_WORD[n.state].glyph} ${n.state === "turn" ? "turn" : STATE_WORD[n.state].word}`;
    ctx.fillStyle = n.state === "waiting" || n.state === "gone" ? text.muted : c;
    ctx.fillText(fit(ctx, WORD, word, room), r.x + NODE_W / 2, r.y + (unknown ? 37 : 32));
    if (n.checkFailedAt !== undefined && n.checkFailedAt > now - REFUSAL_WINDOW_MS) {
      ctx.fillStyle = accents.refused;
      ctx.beginPath();
      ctx.arc(r.x + r.w - 4, r.y + 4, 9, 0, Math.PI * 2);
      ctx.fill();
      ctx.fillStyle = surfaces.void;
      ctx.font = `700 ${MIN_FONT}px ${SANS}`;
      ctx.fillText("✕", r.x + r.w - 4, r.y + 4.5);
    }
  }
  // The keyboard's focus.
  if (focus && "node" in focus) {
    const r = focus.node === "human" || focus.node === "system" || focus.node === "barre" ? hubRect(g, focus.node) : (() => { const n = [...g.nodes.values()].find((x) => x.id === focus.node); return n ? agentRect(n) : undefined; })();
    if (r) {
      ctx.setLineDash([5, 3]);
      ctx.lineWidth = 2;
      ctx.strokeStyle = accents.active;
      ctx.strokeRect(r.x - 7, r.y - 7, r.w + 14, r.h + 14);
      ctx.setLineDash([]);
    }
  }
}


const boxes = new WeakMap<object, { x0: number; y0: number; x1: number; y1: number } | undefined>();

/**
 * What moves, on a layer of its own over the scene, so a frame of it doesn't redraw the scene:
 * the messages on their way (a dot each, in one path; a refused one in the refused accent,
 * stopping where it was refused), a node changing state (the old shape and light fading out over
 * the new, which the scene already draws), a ring where an agent arrived, and a removed agent
 * fading. Returns whether anything is still moving, and whether a refused message just stopped
 * (the scene then draws its mark).
 */
export function drawMotion(ctx: Ctx, g: GraphStore, clock: number, w: number, h: number, res = 1): { moving: boolean; landed: boolean } {
  // Only what was drawn last time is cleared (the box that held it), not the whole layer.
  const prev = boxes.get(ctx);
  if (!boxes.has(ctx)) ctx.clearRect(0, 0, w, h);
  else if (prev) ctx.clearRect(prev.x0, prev.y0, prev.x1 - prev.x0, prev.y1 - prev.y0);
  const box = { x0: Infinity, y0: Infinity, x1: -Infinity, y1: -Infinity };
  const grow = (x: number, y: number, pad: number) => {
    box.x0 = Math.min(box.x0, x - pad);
    box.y0 = Math.min(box.y0, y - pad);
    box.x1 = Math.max(box.x1, x + pad);
    box.y1 = Math.max(box.y1, y + pad);
  };
  let moving = false;
  let landed = false;
  const ok = new Path2D();
  const no = new Path2D();
  let expired = false;
  for (const f of g.flights) {
    const age = clock - f.start;
    if (age >= FLIGHT_MS) expired = true;
    if (f.stopAt !== undefined && age >= FLIGHT_MS * f.stopAt && !f.landed) landed = f.landed = true;
    if (age < 0 || age >= FLIGHT_MS * (f.stopAt ?? 1)) {
      // A refused message that has stopped is drawn as its mark by the scene, not here.
      continue;
    }
    const e = g.edges.get(f.edge);
    const ends = e && edgeEnds(g, e);
    if (!ends) continue;
    const p = along(ends.a, ends.b, f.dir === "out", age / FLIGHT_MS);
    const path = f.stopAt === undefined ? ok : no;
    path.moveTo(p.x + 4, p.y);
    path.arc(p.x, p.y, 4, 0, Math.PI * 2);
    grow(p.x, p.y, 6);
    moving = true;
  }
  if (expired) g.flights = g.flights.filter((f) => clock - f.start < FLIGHT_MS);
  if (moving) {
    ctx.fillStyle = accents.active;
    ctx.fill(ok);
    ctx.fillStyle = accents.refused;
    ctx.fill(no);
  }
  const NAME = `12px ${MONO}`;
  for (const n of g.nodes.values()) {
    const r = agentRect(n);
    if (n.prev !== undefined && n.changedAt !== undefined && clock - n.changedAt < TRANSITION_MS) {
      body(ctx, n.prev, r, res, false, 1 - (clock - n.changedAt) / TRANSITION_MS);
      grow(r.x + r.w / 2, r.y + r.h / 2, r.w / 2 + 40);
      moving = true;
    }
    if (n.appearedAt !== undefined && clock - n.appearedAt < FADE_MS) {
      const t = (clock - n.appearedAt) / FADE_MS;
      ctx.globalAlpha = 1 - t;
      ctx.lineWidth = 2;
      ctx.strokeStyle = accents.active;
      ctx.beginPath();
      ctx.roundRect(r.x - 4 - 12 * t, r.y - 4 - 12 * t, r.w + 8 + 24 * t, r.h + 8 + 24 * t, 8 + 8 * t);
      ctx.stroke();
      ctx.globalAlpha = 1;
      grow(r.x + r.w / 2, r.y + r.h / 2, r.w / 2 + 24);
      moving = true;
    }
  }
  g.leaving = g.leaving.filter((l) => clock - l.at < FADE_MS);
  for (const l of g.leaving) {
    const a = 1 - (clock - l.at) / FADE_MS;
    const r = agentRect(l.node);
    body(ctx, l.node.state, r, res, false, a);
    ctx.globalAlpha = a;
    ctx.textAlign = "center";
    ctx.textBaseline = "middle";
    ctx.fillStyle = text.fg;
    ctx.fillText(fit(ctx, NAME, l.node.ticket || l.node.vm, NODE_W - 24), r.x + NODE_W / 2, r.y + (l.node.ticket ? 16 : 11));
    ctx.globalAlpha = 1;
    grow(r.x + r.w / 2, r.y + r.h / 2, r.w / 2 + 40);
    moving = true;
  }
  boxes.set(ctx, box.x1 < box.x0 ? undefined : box);
  return { moving, landed };
}

/** What the screen reader says for a focused node. */
export function describe(g: GraphStore, s: Selection, now = g.now()): string {
  if ("edge" in s) return `The channel between ${s.vm} and ${s.hub}`;
  if (s.node === "human" || s.node === "system" || s.node === "barre") return `${s.node}`;
  const n = [...g.nodes.values()].find((x) => x.id === s.node);
  if (!n) return "";
  const q = n.state === "question" && n.question?.at !== undefined ? `, ${formatWait(Math.max(0, now - n.question.at))}` : "";
  return `${n.ticket || n.vm + " (ticket unknown)"}, ${STATE_WORD[n.state].word}${q}`;
}
