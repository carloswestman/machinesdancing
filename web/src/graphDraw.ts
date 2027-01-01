// The graph's drawing, as plain functions of a canvas context: no DOM, so it is tested with a
// context that records its calls. Text that agents wrote (ticket ids, VM ids) is drawn as text and
// nothing else: a canvas has no markup.
//
// Everything is drawn at the camera's scale on every draw (never a bitmap stretched): shapes,
// lines and text are vector, so they are crisp at every zoom. The one picture that is scaled is
// the soft glow under a node, which has no edge to blur. How much a node shows follows the zoom
// (see `detailAt`): a dot, its name, or the whole node.
//
// Light on the machine: the glows are drawn once into small sprites (a blur costs far more than
// a copy), text is measured once per string, the edges are drawn a style at a time, and what is
// out of the frame isn't drawn.

import { accents, lines as lineColours, surfaces, text } from "./style/tokens.ts";
import { CANT_WAKE, formatWait } from "./model.ts";
import { avatarSpec, type AvatarSpec } from "./avatar.ts";
import { detailAt, type Cam } from "./camera.ts";
import { edgeParts, hubLabel, hubLines, FADE_MS, FLIGHT_MS, HEAT_HALF_MS, HUB_H, HUB_W, NODE_H, NODE_W, REFUSAL_WINDOW_MS, REFUSED_AT, STATE_WORD, TRANSITION_MS, agentRect, centre, edgeEnds, hubRect, type AgentNode, type AgentState, type GraphStore, type Hub, type Selection } from "./graph.ts";

const MONO = 'ui-monospace, SFMono-Regular, Menlo, Consolas, monospace';
const SANS = 'system-ui, -apple-system, "Segoe UI", Roboto, sans-serif';
/** No text on the canvas is smaller than this (CSS pixels). */
export const MIN_FONT = 11;
/** A parked agent is drawn quieter: its body and its text at this strength. */
const PARKED_DIM = 0.5;
const PARKED_TEXT = 0.75;

const stateColour = { question: accents.human, review: accents.human, blocked: accents.blocked, turn: accents.active, waiting: text.muted, gone: text.muted } as const;
const fill = { question: "#4a3510", review: "#4a3510", blocked: "#2a1d44", turn: "#0f3342", waiting: surfaces.panel, gone: surfaces.panel } as const;
/** The light and the shadow under a node: what needs the human glows and casts the most. */
const glow: Record<AgentState, { blur: number; shadow: number }> = { question: { blur: 26, shadow: 18 }, review: { blur: 26, shadow: 18 }, blocked: { blur: 12, shadow: 14 }, turn: { blur: 6, shadow: 11 }, waiting: { blur: 0, shadow: 9 }, gone: { blur: 0, shadow: 5 } };

type Ctx = CanvasRenderingContext2D;
type Box = { x: number; y: number; w: number; h: number };

/** The outline of a node's shape at scale `s`: the shape alone says its state. */
function shape(ctx: Ctx, state: AgentState, r: Box, s = 1) {
  const { x, y, w, h } = r;
  ctx.beginPath();
  switch (state) {
    case "turn": // a pill
      ctx.roundRect(x, y, w, h, h / 2);
      break;
    case "blocked": {
      // a chamfered block
      const c = 10 * s;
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
    case "review":
    case "question": {
      // a hexagon, pointing at the human
      const c = 14 * s;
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
      ctx.roundRect(x, y, w, h, 4 * s);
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
/**
 * Sets the font, then the string cut with … to fit `max`; the whole string when it fits. It is
 * measured in `font`, once; `draw` (the same font at another size) is what is left set, so a
 * zoom doesn't measure every string again.
 */
function fit(ctx: Ctx, font: string, s: string, max: number, draw = font): string {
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
  ctx.font = draw;
  return t;
}

// The glow of a state, drawn once as a sprite and copied under every node of that state.
const PAD = 44;
const sprites = new Map<string, unknown>();
/** The sprite's resolution follows the zoom in steps (a glow is soft: half, one or two device pixels per pixel). */
const spriteRes = (res: number, s: number) => res * (s <= 0.75 ? 0.5 : s <= 1.25 ? 1 : 2);
function sprite(state: AgentState, res: number): { canvas: unknown; pad: number } | undefined {
  if (typeof OffscreenCanvas === "undefined" && typeof document === "undefined") return undefined;
  const g = glow[state];
  const key = `${state}|${res}`;
  let c = sprites.get(key);
  if (!c) {
    const w = Math.ceil((NODE_W + 2 * PAD) * res);
    const h = Math.ceil((NODE_H + 2 * PAD) * res);
    const cv = typeof OffscreenCanvas !== "undefined" ? new OffscreenCanvas(w, h) : Object.assign(document.createElement("canvas"), { width: w, height: h });
    const sctx = cv.getContext("2d") as Ctx;
    sctx.scale(res, res);
    const box = { x: PAD, y: PAD, w: NODE_W, h: NODE_H };
    // The shadow, under and a little below.
    sctx.shadowColor = "rgba(0,0,0,0.6)";
    sctx.shadowBlur = g.shadow;
    sctx.shadowOffsetY = g.shadow * 0.45;
    shape(sctx, state, box);
    sctx.fillStyle = fill[state];
    sctx.fill();
    // The light of its state.
    if (g.blur) {
      sctx.shadowColor = stateColour[state];
      sctx.shadowBlur = g.blur;
      sctx.shadowOffsetY = 0;
      shape(sctx, state, box);
      sctx.fillStyle = stateColour[state];
      sctx.fill();
    }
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
  // The sizes of 100% and of what Fit and Follow show (50% to 75%); one drawn the first time it is wanted, at 200%, would stall a frame.
  const todo = [res, res * 0.5].flatMap((r) => (Object.keys(glow) as AgentState[]).filter((st) => !sprites.has(`${st}|${r}`)).map((st) => [st, r] as const));
  let stopped = false;
  let t: ReturnType<typeof setTimeout> | undefined;
  const next = () => {
    t = undefined;
    const next1 = todo.shift();
    if (stopped || !next1) return;
    sprite(next1[0], next1[1]);
    t = setTimeout(next, 0);
  };
  t = setTimeout(next, 0);
  return () => {
    stopped = true;
    if (t !== undefined) clearTimeout(t);
  };
}

/**
 * A node's text (its name, and its state's word when the zoom shows the whole node). The scene draws it,
 * and the motion layer draws it again over a state change's fading body, which would otherwise cover it.
 */
/** A parked agent is drawn quieter, unless its wake keeps failing: that one must stand out. */
export function quiet(n: AgentNode): boolean {
  return !!n.parked && !n.wakeFailing;
}

/** The word on a node: its state, then "parked", then "can't wake" when its wake keeps failing. */
export function nodeWord(n: AgentNode, now: number): string {
  const base = n.state === "question" && n.question?.at !== undefined ? `? ${formatWait(Math.max(0, now - n.question.at))}` : n.parked && n.state === "waiting" ? (n.wakeFailing ? "parked" : "◌ parked") : `${STATE_WORD[n.state].glyph} ${n.state === "turn" ? "turn" : STATE_WORD[n.state].word}`;
  return base + (n.parked && n.state !== "waiting" ? " · parked" : "") + (n.wakeFailing ? (n.parked ? "" : " ·") + ` · ${CANT_WAKE}` : "");
}

const specs = new Map<string, AvatarSpec>();
/** A node's avatar, `size` px at (x, y): a rounded square of its 7×7 cells, drawn crisp (no smoothing, whole-pixel cells where it can). */
function avatar(ctx: Ctx, n: AgentNode, lead: boolean, x: number, y: number, size: number): void {
  const seed = n.ticket || n.role; // never the VM: the ticket keeps the avatar across restarts
  const key = `${lead ? "m" : "p"}|${seed}`;
  let a = specs.get(key);
  if (!a) specs.set(key, (a = avatarSpec(seed, lead ? "messages" : "pull-request")));
  const cell = size / 7;
  ctx.beginPath();
  ctx.roundRect(x, y, size, size, size * 0.22);
  ctx.fillStyle = a.tile;
  ctx.fill();
  ctx.fillStyle = a.pattern;
  for (let r = 0; r < 7; r++) for (let c = 0; c < 7; c++) if (a.cells[r][c]) ctx.fillRect(Math.round(x + c * cell), Math.round(y + r * cell), Math.ceil(cell), Math.ceil(cell));
}

function label(ctx: Ctx, n: AgentNode, tag: string | undefined, r: Box, detail: "name" | "full", k: number, now: number, c: string): void {
  const tk = Math.max(1, k);
  const NAME = `12px ${MONO}`;
  const WORD = `600 ${MIN_FONT}px ${SANS}`;
  ctx.textAlign = "center";
  ctx.textBaseline = "middle";
  ctx.fillStyle = text.fg;
  if (quiet(n)) ctx.globalAlpha = PARKED_TEXT;
  if (detail === "name") {
    ctx.fillText(fit(ctx, `${MIN_FONT}px ${MONO}`, n.ticket || n.vm, Math.max(10, r.w - 10)), r.x + r.w / 2, r.y + r.h / 2 + 0.5);
    ctx.globalAlpha = 1;
    return;
  }
  // The whole node. Text keeps 11 px at least, so a node a little under 100% is still read; it is laid out in the node's own units.
  // The avatar sits at the left, beside the name; the text is centred in what is left.
  const AV = 22;
  const left = 6 + AV + 4;
  const room = ((NODE_W - 8 - left) * k) / tk;
  const cx = r.x + (left + (NODE_W - 8 - left) / 2) * k;
  avatar(ctx, n, tag !== undefined, r.x + 6 * k, r.y + (r.h - AV * k) / 2, AV * k);
  const NAMEZ = `${12 * tk}px ${MONO}`;
  const WORDZ = `600 ${MIN_FONT * tk}px ${SANS}`;
  // A node whose ticket isn't known is named by its VM (so two can be told apart), with "ticket unknown" under it.
  const unknown = !n.ticket;
  ctx.fillText(fit(ctx, NAME, n.ticket || n.vm, room, NAMEZ), cx, r.y + (unknown ? 11 : 16) * k);
  if (unknown) {
    ctx.fillStyle = text.muted;
    ctx.fillText(fit(ctx, WORD, "ticket unknown", room, WORDZ), cx, r.y + 24 * k);
  }
  let word = (tag ? `${tag} · ` : "") + nodeWord(n, now);
  // On a node too narrow for the whole word, what matters most is kept: that it can't wake.
  if (n.wakeFailing && width(ctx, WORD, word) > room) word = `${tag ? `${tag} · ` : ""}${CANT_WAKE}`;
  ctx.fillStyle = n.wakeFailing ? accents.blocked : n.state === "waiting" || n.state === "gone" ? text.muted : c;
  ctx.fillText(fit(ctx, WORD, word, room, WORDZ), cx, r.y + (unknown ? 37 : 32) * k);
  if (n.checkFailedAt !== undefined && n.checkFailedAt > now - REFUSAL_WINDOW_MS) {
    ctx.fillStyle = accents.refused;
    ctx.beginPath();
    ctx.arc(r.x + r.w - 4 * k, r.y + 4 * k, 9 * k, 0, Math.PI * 2);
    ctx.fill();
    ctx.fillStyle = surfaces.void;
    ctx.font = `700 ${MIN_FONT * tk}px ${SANS}`;
    ctx.fillText("✕", r.x + r.w - 4 * k, r.y + 4.5 * k);
  }
  ctx.globalAlpha = 1;
}

/** A node's body in one state at scale `s`: its light and shadow, its shape, its fill and its outline. `alpha` is for a transition. */
function body(ctx: Ctx, state: AgentState, r: Box, res: number, flat: boolean, alpha: number, s = 1, parked = false, cant = false) {
  if (alpha <= 0) return;
  ctx.globalAlpha = parked && state !== "question" && state !== "review" ? alpha * PARKED_DIM : alpha;
  const sp = flat ? undefined : sprite(state, spriteRes(res, s));
  if (sp) (ctx as unknown as { drawImage(i: unknown, x: number, y: number, w: number, h: number): void }).drawImage(sp.canvas, r.x - sp.pad * s, r.y - sp.pad * s, (NODE_W + 2 * sp.pad) * s, (NODE_H + 2 * sp.pad) * s);
  shape(ctx, state, r, s);
  ctx.fillStyle = fill[state];
  ctx.fill();
  ctx.lineWidth = Math.max(1, (state === "question" || state === "review" ? 3 : state === "blocked" || cant ? 2.5 : 1.5) * Math.min(s, 1.5));
  ctx.setLineDash(state === "gone" ? [4, 3] : []);
  ctx.strokeStyle = cant ? accents.blocked : stateColour[state];
  ctx.stroke();
  ctx.setLineDash([]);
  ctx.globalAlpha = 1;
}

/** A lead's second outline, inside the body's, in the state's own colour. */
function lead(ctx: Ctx, state: AgentState, r: Box, s: number) {
  const d = 4 * s;
  ctx.lineWidth = Math.max(1, Math.min(s, 1.5));
  ctx.strokeStyle = stateColour[state];
  ctx.globalAlpha = 0.8;
  ctx.beginPath();
  ctx.roundRect(r.x + d, r.y + d, r.w - 2 * d, r.h - 2 * d, 4 * s);
  ctx.stroke();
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

/** A node's rectangle in the frame, and the scale it is drawn at. */
function onScreen(c: Cam, n: AgentNode): Box {
  const r = agentRect(n);
  return { x: (r.x - c.x) * c.k, y: (r.y - c.y) * c.k, w: r.w * c.k, h: r.h * c.k };
}

/** The glyph a dot carries when its agent needs the human. */
const NEED_GLYPH = { question: "?", review: "?", blocked: "■", refused: "✕" } as const;
const needColour = { question: accents.human, review: accents.human, blocked: accents.blocked, refused: accents.refused } as const;

/** The size of a dot (radius, frame pixels). */
const DOT = 5;

/** The background grid. It moves at half the speed of the nodes when the camera pans (parallax), so it reads as deeper; without motion it is fixed to the world. */
const GRID = 56;
const PARALLAX = 0.5;
function grid(ctx: Ctx, c: Cam, w: number, h: number, parallax: boolean) {
  const gk = parallax ? (1 + c.k) / 2 : c.k;
  const ox = parallax ? c.x * PARALLAX : c.x;
  const oy = parallax ? c.y * PARALLAX : c.y;
  const step = GRID * gk;
  if (step < 8) return;
  const x0 = -(ox * gk) % step;
  const y0 = -(oy * gk) % step;
  ctx.beginPath();
  for (let x = x0 < 0 ? x0 + step : x0; x <= w; x += step) {
    ctx.moveTo(Math.round(x) + 0.5, 0);
    ctx.lineTo(Math.round(x) + 0.5, h);
  }
  for (let y = y0 < 0 ? y0 + step : y0; y <= h; y += step) {
    ctx.moveTo(0, Math.round(y) + 0.5);
    ctx.lineTo(w, Math.round(y) + 0.5);
  }
  ctx.lineWidth = 1;
  ctx.strokeStyle = lineColours.line;
  ctx.globalAlpha = 0.35;
  ctx.stroke();
  ctx.globalAlpha = 1;
}

/**
 * `res`: device pixels per CSS pixel, for the sprites. `clock`: the motion clock (ms), the graph's
 * `clock()`. `flat`: no glow of any kind. The camera is the graph's (`g.camera`) and the frame is
 * `g.view`. Motion is drawn only when `g.animate`. The caller has cleared the frame.
 */
export function drawGraph(ctx: Ctx, g: GraphStore, sel: Selection | undefined, focus: Selection | undefined, now: number, res = 1, clock = 0, flat = false): void {
  const motion = g.animate && !flat;
  const cam = g.camera.c;
  const k = cam.k;
  const view = g.view;
  const detail = detailAt(k);
  // Text and marks don't shrink below their size at 100% (and are crisp at every zoom); they grow with the zoom in quarters.
  const fs = Math.round(Math.max(1, Math.min(k, 2)) * 4) / 4;
  const px = (x: number) => (x - cam.x) * k;
  const py = (y: number) => (y - cam.y) * k;
  const lw = (w: number) => Math.max(1, w * Math.min(k, 1.5));
  grid(ctx, cam, view.w, view.h, motion);
  const refusedFlying = new Set<string>();
  for (const f of g.flights) if (f.stopAt !== undefined && clock - f.start < FLIGHT_MS * f.stopAt) refusedFlying.add(f.edge);
  const selEdge = sel && "edge" in sel ? sel.edge : undefined;
  ctx.textBaseline = "middle";
  // Edges, a style at a time: faint when quiet, heavier with traffic, red where something was refused.
  type Seg = [number, number, number, number];
  type Style = { stroke: string; w: number; dash: number[]; path: Seg[] };
  const styles = new Map<string, Style>();
  const labels: { x: number; y: number; passed: string; refused: string }[] = [];
  const marks: { x: number; y: number }[] = [];
  // The glow of an edge follows its recent traffic: three levels, a stroke each.
  const heated: Seg[][] = [[], [], []];
  const pad = 30;
  for (const e of g.edges.values()) {
    const ends = edgeEnds(g, e);
    if (!ends) continue;
    const seg: Seg = [px(ends.a.x), py(ends.a.y), px(ends.b.x), py(ends.b.y)];
    if ((seg[0] < -pad && seg[2] < -pad) || (seg[0] > view.w + pad && seg[2] > view.w + pad) || (seg[1] < -pad && seg[3] < -pad) || (seg[1] > view.h + pad && seg[3] > view.h + pad)) continue;
    if (motion && e.heat > 0) {
      const h = e.heat * 0.5 ** ((clock - e.heatAt) / HEAT_HALF_MS);
      if (h >= 0.3) heated[h < 1 ? 0 : h < 2.5 ? 1 : 2].push(seg);
    }
    const c = g.counts(e, now);
    const n = c.passed + c.refused;
    const refused = g.marked(e.lastRefusal, now);
    const parts = edgeParts(c.passed, c.refused, refused);
    const allRefused = parts.allRefused;
    const stroke = e.id === selEdge ? accents.active : allRefused ? accents.refused : n > 0 ? "#5d718c" : lineColours.line;
    const w = lw(e.id === selEdge ? 3 : 1 + Math.min(2.5, Math.log2(n + 1) * 0.6));
    const key = `${stroke}|${w.toFixed(1)}|${e.hub === "barre"}`;
    let st = styles.get(key);
    if (!st) styles.set(key, (st = { stroke, w, dash: e.hub === "barre" ? [4, 4] : [], path: [] }));
    st.path.push(seg);
    if (refused && e.lastRefusal?.dir && !refusedFlying.has(e.id)) {
      const m = along(ends.a, ends.b, e.lastRefusal.dir === "out", REFUSED_AT);
      marks.push({ x: px(m.x), y: py(m.y) });
    }
    // A count is said where it can be read: not when the nodes are dots (a refusal's ✕ still is).
    if (n > 0 && (k >= 0.5 || refused)) {
      const t = e.hub === "system" ? 0.3 : 0.42;
      labels.push({ x: seg[0] + (seg[2] - seg[0]) * t, y: seg[1] + (seg[3] - seg[1]) * t, passed: parts.passed, refused: parts.refused });
    }
  }
  heated.forEach((path, i) => {
    if (!path.length) return;
    ctx.beginPath();
    for (const [x1, y1, x2, y2] of path) {
      ctx.moveTo(x1, y1);
      ctx.lineTo(x2, y2);
    }
    ctx.lineWidth = lw(5 + i * 2);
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
    ctx.font = `700 ${MIN_FONT * fs}px ${SANS}`;
    ctx.textAlign = "center";
    for (const m of marks) {
      ctx.fillStyle = accents.refused;
      ctx.beginPath();
      ctx.arc(m.x, m.y, 8 * fs, 0, Math.PI * 2);
      ctx.fill();
      ctx.fillStyle = surfaces.void;
      ctx.fillText("✕", m.x, m.y + 0.5);
    }
  }
  // The counts and the refusals' marks, over the lines.
  const LABEL = `${MIN_FONT * fs}px ${MONO}`;
  ctx.font = LABEL;
  ctx.textAlign = "center";
  ctx.lineWidth = 1;
  for (const l of labels) {
    const wp = width(ctx, LABEL, l.passed);
    const wr = l.refused ? width(ctx, LABEL, l.refused) : 0;
    const w = wp + wr + 10 * fs;
    const allRefused = l.passed === "0" && !!l.refused;
    ctx.fillStyle = surfaces.raised;
    ctx.strokeStyle = allRefused ? accents.refused : lineColours.line;
    ctx.beginPath();
    ctx.roundRect(l.x - w / 2, l.y - 9 * fs, w, 18 * fs, 9 * fs);
    ctx.fill();
    ctx.stroke();
    ctx.textAlign = "left";
    ctx.fillStyle = allRefused ? accents.refused : text.fg;
    ctx.fillText(l.passed, l.x - w / 2 + 5 * fs, l.y);
    if (l.refused) {
      ctx.fillStyle = accents.refused;
      ctx.fillText(l.refused, l.x - w / 2 + 5 * fs + wp, l.y);
    }
    ctx.textAlign = "center";
  }
  // Hubs: they keep a size you can read (at 70% of theirs at least), and a rectangle centred where they are.
  const hs = Math.max(k, 0.7);
  for (const h of ["human", "system", "barre"] as Hub[]) {
    const wr = hubRect(g, h);
    const c = centre(wr);
    const r = { x: px(c.x) - (HUB_W * hs) / 2, y: py(c.y) - (HUB_H * hs) / 2, w: HUB_W * hs, h: HUB_H * hs };
    if (r.x + r.w < 0 || r.y + r.h < 0 || r.x > view.w || r.y > view.h) continue;
    const on = sel && "node" in sel && sel.node === h;
    ctx.fillStyle = surfaces.panel;
    ctx.strokeStyle = on ? accents.active : "#5d718c";
    ctx.lineWidth = on ? 3 : 1.5;
    ctx.beginPath();
    if (h === "barre") ctx.roundRect(r.x, r.y, r.w, r.h, [0, 0, 14 * hs, 14 * hs]);
    else ctx.roundRect(r.x, r.y, r.w, r.h, 4 * hs);
    ctx.fill();
    ctx.stroke();
    ctx.fillStyle = text.fg;
    ctx.font = `600 ${12 * fs}px ${SANS}`;
    const [name, sub] = hubLines(h);
    ctx.fillText(name, r.x + r.w / 2, r.y + r.h / 2 - (sub ? 7 * fs : 0));
    if (sub) {
      ctx.font = `${MIN_FONT * fs}px ${SANS}`;
      ctx.fillStyle = text.muted;
      ctx.fillText(sub, r.x + r.w / 2, r.y + r.h / 2 + 9 * fs);
    }
  }
  // Agents, as much as the zoom lets be read: a dot, its name, or the whole node (shape, light and a glyph with a word).
  const need = g.needs(now);
  for (const n of g.nodes.values()) {
    const r = onScreen(cam, n);
    if (r.x + r.w < -pad || r.y + r.h < -pad || r.x > view.w + pad || r.y > view.h + pad) continue;
    const c = stateColour[n.state];
    const selected = sel && "node" in sel && sel.node === n.id;
    if (detail === "dot") {
      const cx = r.x + r.w / 2;
      const cy = r.y + r.h / 2;
      const why = need.get(n.vm);
      const rad = why === "question" ? DOT + 2 : DOT;
      if (why && !flat) {
        ctx.globalAlpha = why === "question" ? 0.35 : 0.25;
        ctx.fillStyle = why === "refused" ? accents.refused : c;
        ctx.beginPath();
        ctx.arc(cx, cy, rad + 5, 0, Math.PI * 2);
        ctx.fill();
        ctx.globalAlpha = 1;
      }
      ctx.fillStyle = c;
      if (quiet(n)) ctx.globalAlpha = PARKED_TEXT;
      ctx.beginPath();
      ctx.arc(cx, cy, rad, 0, Math.PI * 2);
      ctx.fill();
      ctx.globalAlpha = 1;
      if (selected) {
        ctx.lineWidth = 2;
        ctx.strokeStyle = text.fg;
        ctx.beginPath();
        ctx.arc(cx, cy, rad + 4, 0, Math.PI * 2);
        ctx.stroke();
      }
      if (why) {
        // What needs you is still marked by its glyph.
        ctx.font = `700 ${MIN_FONT}px ${SANS}`;
        ctx.textAlign = "left";
        ctx.fillStyle = needColour[why];
        ctx.fillText(NEED_GLYPH[why], cx + rad + 4, cy + 0.5);
        ctx.textAlign = "center";
      }
      continue;
    }
    body(ctx, n.state, r, res, flat, 1, k, quiet(n), !!n.wakeFailing);
    if (g.look(n).doubleOutline) lead(ctx, n.state, r, k);
    if (selected) {
      ctx.lineWidth = 2;
      ctx.strokeStyle = text.fg;
      ctx.strokeRect(r.x - 4, r.y - 4, r.w + 8, r.h + 8);
    }
    label(ctx, n, g.look(n).tag, r, detail, k, now, c);
  }
  // The keyboard's focus.
  if (focus && "node" in focus) {
    const n = [...g.nodes.values()].find((x) => x.id === focus.node);
    let r: Box | undefined;
    if (focus.node === "human" || focus.node === "system" || focus.node === "barre") {
      const c = centre(hubRect(g, focus.node));
      r = { x: px(c.x) - (HUB_W * hs) / 2, y: py(c.y) - (HUB_H * hs) / 2, w: HUB_W * hs, h: HUB_H * hs };
    } else if (n) r = onScreen(cam, n);
    if (r) {
      if (n && detail === "dot") r = { x: r.x + r.w / 2 - DOT, y: r.y + r.h / 2 - DOT, w: 2 * DOT, h: 2 * DOT };
      ctx.setLineDash([5, 3]);
      ctx.lineWidth = 2;
      ctx.strokeStyle = accents.active;
      ctx.strokeRect(r.x - 7, r.y - 7, r.w + 14, r.h + 14);
      ctx.setLineDash([]);
    }
  }
}

const boxes = new WeakMap<object, { x0: number; y0: number; x1: number; y1: number } | undefined>();

/** How long, and how far behind its dot, a message's trail reaches (the part of the edge it covers). */
const TRAIL_STEPS = 4;
const TRAIL_STEP = 0.05;
const TRAIL_ALPHA = [0.55, 0.38, 0.22, 0.1];
/** How a need pulses, slowly: a question most, a blocked agent less, a refusal least (period ms, strength 0 to 1), as the weights go. */
export const PULSE = { question: { period: 2400, strength: 0.9 }, review: { period: 2400, strength: 0.9 }, blocked: { period: 3200, strength: 0.55 }, refused: { period: 4200, strength: 0.3 } } as const;

/**
 * What moves, on a layer of its own over the scene, so a frame of it doesn't redraw the scene:
 * the messages on their way (a dot each with a short fading trail; a refused one in the refused
 * accent, stopping where it was refused, its trail fading there), a node changing state (the old
 * shape and light fading out over the new, which the scene already draws), a ring where an agent
 * arrived, a removed agent fading, and the slow pulse of an agent that needs the human. It is
 * drawn at the camera's scale. Returns whether anything of the messages and states is still moving
 * (`moving`: the frames are watched for the flat fallback), whether a pulse is going (`pulsing`),
 * and whether a refused message just stopped (the scene then draws its mark).
 */
export function drawMotion(ctx: Ctx, g: GraphStore, clock: number, w: number, h: number, res = 1): { moving: boolean; landed: boolean; pulsing: boolean } {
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
  const cam = g.camera.c;
  const k = cam.k;
  const detail = detailAt(k);
  const px = (x: number) => (x - cam.x) * k;
  const py = (y: number) => (y - cam.y) * k;
  const dot = Math.min(1.5, Math.max(0.75, k));
  let moving = false;
  let landed = false;
  const ok = new Path2D();
  const no = new Path2D();
  const trailOk: Path2D[] = [];
  const trailNo: Path2D[] = [];
  const fades: number[] = [];
  let expired = false;
  for (const f of g.flights) {
    const age = clock - f.start;
    if (age >= FLIGHT_MS) expired = true;
    if (f.stopAt !== undefined && age >= FLIGHT_MS * f.stopAt && !f.landed) landed = f.landed = true;
    if (age < 0 || age >= FLIGHT_MS) continue;
    const e = g.edges.get(f.edge);
    const ends = e && edgeEnds(g, e);
    if (!ends) continue;
    const end = FLIGHT_MS * (f.stopAt ?? 1);
    const head = Math.min(age, end) / FLIGHT_MS;
    // A refused message's dot stops at its mark (the scene draws that); its trail stays there a moment and fades.
    const fade = age < end ? 1 : 1 - (age - end) / (FLIGHT_MS - end);
    if (age < end) {
      const p = along(ends.a, ends.b, f.dir === "out", head);
      const sx = px(p.x);
      const sy = py(p.y);
      const path = f.stopAt === undefined ? ok : no;
      path.moveTo(sx + 4 * dot, sy);
      path.arc(sx, sy, 4 * dot, 0, Math.PI * 2);
      grow(sx, sy, 6 * dot);
    }
    const tp = f.stopAt === undefined ? trailOk : trailNo;
    for (let j = 0; j < (g.lite ? 0 : TRAIL_STEPS); j++) {
      const f1 = head - j * TRAIL_STEP;
      if (f1 <= 0) break;
      const a = along(ends.a, ends.b, f.dir === "out", f1);
      const b = along(ends.a, ends.b, f.dir === "out", Math.max(0, f1 - TRAIL_STEP));
      (tp[j] ??= new Path2D()).moveTo(px(a.x), py(a.y));
      tp[j].lineTo(px(b.x), py(b.y));
      fades[j] = Math.max(fades[j] ?? 0, fade);
      grow(px(a.x), py(a.y), 5);
      grow(px(b.x), py(b.y), 5);
    }
    moving = true;
  }
  if (expired) g.flights = g.flights.filter((f) => clock - f.start < FLIGHT_MS);
  if (moving) {
    // Trails first (fading with the distance behind the dot), then the dots.
    ctx.lineCap = "round";
    ctx.lineWidth = 3 * dot;
    for (const [paths, colour] of [[trailOk, accents.active], [trailNo, accents.refused]] as const) {
      ctx.strokeStyle = colour;
      paths.forEach((p, j) => {
        if (!p) return;
        ctx.globalAlpha = TRAIL_ALPHA[j] * (fades[j] ?? 1);
        ctx.stroke(p);
      });
    }
    ctx.globalAlpha = 1;
    ctx.lineCap = "butt";
    ctx.fillStyle = accents.active;
    ctx.fill(ok);
    ctx.fillStyle = accents.refused;
    ctx.fill(no);
  }
  const NAME = `12px ${MONO}`;
  const need = g.needs();
  let pulsing = false;
  for (const n of g.nodes.values()) {
    const r = onScreen(cam, n);
    if (r.x + r.w < -40 || r.y + r.h < -40 || r.x > w + 40 || r.y > h + 40) continue;
    if (detail !== "dot" && n.prev !== undefined && n.changedAt !== undefined && clock - n.changedAt < TRANSITION_MS) {
      body(ctx, n.prev, r, res, false, 1 - (clock - n.changedAt) / TRANSITION_MS, k, quiet(n), !!n.wakeFailing);
      // The old body covers the text under it on the scene: say it again.
      label(ctx, n, g.look(n).tag, r, detail, k, g.now(), stateColour[n.state]);
      grow(r.x + r.w / 2, r.y + r.h / 2, r.w / 2 + 40 * k);
      moving = true;
    }
    if (n.appearedAt !== undefined && clock - n.appearedAt < FADE_MS) {
      const t = (clock - n.appearedAt) / FADE_MS;
      ctx.globalAlpha = 1 - t;
      ctx.lineWidth = 2;
      ctx.strokeStyle = accents.active;
      ctx.beginPath();
      const d = (4 + 12 * t) * Math.max(0.5, k);
      ctx.roundRect(r.x - d, r.y - d, r.w + 2 * d, r.h + 2 * d, (8 + 8 * t) * k);
      ctx.stroke();
      ctx.globalAlpha = 1;
      grow(r.x + r.w / 2, r.y + r.h / 2, r.w / 2 + 24 * Math.max(0.5, k));
      moving = true;
    }
    const why = g.lite ? undefined : need.get(n.vm);
    if (why) {
      // The slow pulse of what needs the human: a ring that swells and fades, by weight.
      const { period, strength } = PULSE[why];
      const phase = 0.5 - 0.5 * Math.cos((2 * Math.PI * (clock % period)) / period);
      const gap = 3 + 6 * phase;
      ctx.globalAlpha = strength * (1 - phase) * 0.9 + 0.05;
      ctx.lineWidth = 2;
      ctx.strokeStyle = why === "refused" ? accents.refused : stateColour[n.state];
      if (detail === "dot") {
        ctx.beginPath();
        ctx.arc(r.x + r.w / 2, r.y + r.h / 2, DOT + gap, 0, Math.PI * 2);
      } else shape(ctx, n.state, { x: r.x - gap, y: r.y - gap, w: r.w + 2 * gap, h: r.h + 2 * gap }, k);
      ctx.stroke();
      ctx.globalAlpha = 1;
      grow(r.x + r.w / 2, r.y + r.h / 2, Math.max(r.w, 2 * DOT) / 2 + 12);
      pulsing = true;
    }
  }
  g.leaving = g.leaving.filter((l) => clock - l.at < FADE_MS);
  for (const l of g.leaving) {
    if (detail === "dot") continue;
    const a = 1 - (clock - l.at) / FADE_MS;
    const r = onScreen(cam, l.node);
    body(ctx, l.node.state, r, res, false, a, k, quiet(l.node), !!l.node.wakeFailing);
    ctx.globalAlpha = a;
    ctx.textAlign = "center";
    ctx.textBaseline = "middle";
    ctx.fillStyle = text.fg;
    ctx.fillText(fit(ctx, detail === "name" ? `${MIN_FONT}px ${MONO}` : NAME, l.node.ticket || l.node.vm, (NODE_W - 24) * k), r.x + r.w / 2, r.y + (l.node.ticket ? 16 : 11) * k);
    ctx.globalAlpha = 1;
    grow(r.x + r.w / 2, r.y + r.h / 2, r.w / 2 + 40 * k);
    moving = true;
  }
  boxes.set(ctx, box.x1 < box.x0 ? undefined : box);
  return { moving, landed, pulsing };
}

/** What the screen reader says for a focused node. */
export function describe(g: GraphStore, s: Selection, now = g.now()): string {
  if ("edge" in s) return `The channel between ${s.vm} and ${s.hub}`;
  if (s.node === "human" || s.node === "system" || s.node === "barre") return s.node === "system" ? hubLabel("system") : `${s.node}`;
  const n = [...g.nodes.values()].find((x) => x.id === s.node);
  if (!n) return "";
  const q = n.state === "question" && n.question?.at !== undefined ? `, ${formatWait(Math.max(0, now - n.question.at))}` : "";
  return `${g.look(n).tag ? `${g.look(n).tag}, ` : ""}${n.ticket || n.vm + " (ticket unknown)"}, ${STATE_WORD[n.state].word}${q}`;
}
