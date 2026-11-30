// The graph's drawing, as plain functions of a canvas context: no DOM, so it is tested with a
// context that records its calls. Text that agents wrote (ticket ids, VM ids) is drawn as text and
// nothing else: a canvas has no markup.
//
// Light on the machine: the glows are drawn once into small sprites (a blur costs far more than
// a copy), text is measured once per string, and the edges are drawn a style at a time.

import { accents, lines as lineColours, surfaces, text } from "./style/tokens.ts";
import { formatWait } from "./model.ts";
import { HUB_H, HUB_W, NODE_H, NODE_W, REFUSAL_WINDOW_MS, STATE_WORD, agentRect, edgeEnds, hubRect, type AgentState, type GraphStore, type Hub, type Selection } from "./graph.ts";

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

/** `res`: device pixels per CSS pixel, for the sprites. */
export function drawGraph(ctx: Ctx, g: GraphStore, sel: Selection | undefined, focus: Selection | undefined, now: number, res = 1) {
  const selEdge = sel && "edge" in sel ? sel.edge : undefined;
  ctx.textBaseline = "middle";
  // Edges, a style at a time: faint when quiet, heavier with traffic, red where something was refused.
  type Style = { stroke: string; w: number; dash: number[]; path: [number, number, number, number][] };
  const styles = new Map<string, Style>();
  const labels: { x: number; y: number; label: string; refused: boolean }[] = [];
  for (const e of g.edges.values()) {
    const ends = edgeEnds(g, e);
    if (!ends) continue;
    const n = g.count(e, now);
    const refused = g.marked(e.lastRefusal, now);
    const stroke = e.id === selEdge ? accents.active : refused ? accents.refused : n > 0 ? "#5d718c" : lineColours.line;
    const w = e.id === selEdge ? 3 : 1 + Math.min(2.5, Math.log2(n + 1) * 0.6);
    const key = `${stroke}|${w.toFixed(1)}|${e.hub === "barre"}`;
    let st = styles.get(key);
    if (!st) styles.set(key, (st = { stroke, w, dash: e.hub === "barre" ? [4, 4] : [], path: [] }));
    st.path.push([ends.a.x, ends.a.y, ends.b.x, ends.b.y]);
    if (n > 0 || refused) {
      const t = e.hub === "system" ? 0.3 : 0.42;
      labels.push({ x: ends.a.x + (ends.b.x - ends.a.x) * t, y: ends.a.y + (ends.b.y - ends.a.y) * t, label: `${refused ? "✕ " : ""}${n}`, refused });
    }
  }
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
    const sp = sprite(n.state, res);
    if (sp) (ctx as unknown as { drawImage(i: unknown, x: number, y: number, w: number, h: number): void }).drawImage(sp.canvas, r.x - sp.pad, r.y - sp.pad, NODE_W + 2 * sp.pad, NODE_H + 2 * sp.pad);
    shape(ctx, n.state, r);
    ctx.fillStyle = fill[n.state];
    ctx.fill();
    ctx.lineWidth = n.state === "question" ? 3 : n.state === "blocked" ? 2.5 : 1.5;
    ctx.setLineDash(n.state === "gone" ? [4, 3] : []);
    ctx.strokeStyle = c;
    ctx.stroke();
    ctx.setLineDash([]);
    if (selected) {
      ctx.lineWidth = 2;
      ctx.strokeStyle = text.fg;
      ctx.strokeRect(r.x - 4, r.y - 4, r.w + 8, r.h + 8);
    }
    ctx.textAlign = "center";
    ctx.fillStyle = text.fg;
    const room = NODE_W - 24;
    ctx.fillText(fit(ctx, NAME, n.ticket, room), r.x + NODE_W / 2, r.y + 16);
    const word = n.state === "question" && n.question?.at !== undefined ? `? ${formatWait(Math.max(0, now - n.question.at))}` : `${STATE_WORD[n.state].glyph} ${n.state === "turn" ? "turn" : STATE_WORD[n.state].word}`;
    ctx.fillStyle = n.state === "waiting" || n.state === "gone" ? text.muted : c;
    ctx.fillText(fit(ctx, WORD, word, room), r.x + NODE_W / 2, r.y + 32);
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

/** What the screen reader says for a focused node. */
export function describe(g: GraphStore, s: Selection, now = g.now()): string {
  if ("edge" in s) return `The channel between ${s.vm} and ${s.hub}`;
  if (s.node === "human" || s.node === "system" || s.node === "barre") return `${s.node}`;
  const n = [...g.nodes.values()].find((x) => x.id === s.node);
  if (!n) return "";
  const q = n.state === "question" && n.question?.at !== undefined ? `, ${formatWait(Math.max(0, now - n.question.at))}` : "";
  return `${n.ticket}, ${STATE_WORD[n.state].word}${q}`;
}
