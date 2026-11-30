// The graph's drawing, as plain functions of a canvas context: no DOM, so it is tested with a
// context that records its calls. Text that agents wrote (ticket ids, VM ids) is drawn as text and
// nothing else: a canvas has no markup.

import { accents, lines as lineColours, surfaces, text } from "./style/tokens.ts";
import { formatWait } from "./model.ts";
import { HUB_H, HUB_W, NODE_W, REFUSAL_WINDOW_MS, STATE_WORD, agentRect, edgeEnds, hubRect, type AgentNode, type GraphStore, type Hub, type Selection } from "./graph.ts";

const MONO = 'ui-monospace, SFMono-Regular, Menlo, Consolas, monospace';
const SANS = 'system-ui, -apple-system, "Segoe UI", Roboto, sans-serif';

const stateColour = { question: accents.human, blocked: accents.blocked, turn: accents.active, waiting: text.muted, gone: text.muted } as const;

type Ctx = CanvasRenderingContext2D;

/** The outline of a node's shape: the shape alone says its state. */
function shape(ctx: Ctx, n: AgentNode, r: { x: number; y: number; w: number; h: number }) {
  const { x, y, w, h } = r;
  ctx.beginPath();
  switch (n.state) {
    case "turn": // a pill
      ctx.roundRect(x, y, w, h, h / 2);
      break;
    case "blocked": {
      // a chamfered block
      const c = 9;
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

function clip(ctx: Ctx, s: string, max: number): string {
  if (ctx.measureText(s).width <= max) return s;
  let t = s;
  while (t.length > 1 && ctx.measureText(t + "…").width > max) t = t.slice(0, -1);
  return t + "…";
}

export function drawGraph(ctx: Ctx, g: GraphStore, sel: Selection | undefined, focus: Selection | undefined, now: number) {
  const H = g.height;
  const selEdge = sel && "edge" in sel ? sel.edge : undefined;
  ctx.textBaseline = "middle";
  // Edges: faint when quiet, heavier with traffic, red where something was refused.
  for (const e of g.edges.values()) {
    const ends = edgeEnds(g, e);
    if (!ends) continue;
    const n = g.count(e, now);
    const refused = g.marked(e.lastRefusal, now);
    ctx.beginPath();
    ctx.moveTo(ends.a.x, ends.a.y);
    ctx.lineTo(ends.b.x, ends.b.y);
    ctx.lineWidth = e.id === selEdge ? 3 : 1 + Math.min(2.5, Math.log2(n + 1) * 0.6);
    ctx.strokeStyle = e.id === selEdge ? accents.active : refused ? accents.refused : n > 0 ? "#5d718c" : lineColours.line;
    ctx.setLineDash(e.hub === "barre" ? [4, 4] : []);
    ctx.stroke();
  }
  ctx.setLineDash([]);
  // The counts and the refusals' marks, over the lines.
  ctx.font = `10px ${MONO}`;
  ctx.textAlign = "center";
  for (const e of g.edges.values()) {
    const ends = edgeEnds(g, e);
    if (!ends) continue;
    const n = g.count(e, now);
    const refused = g.marked(e.lastRefusal, now);
    if (n === 0 && !refused) continue;
    const t = e.hub === "system" ? 0.3 : 0.42;
    const x = ends.a.x + (ends.b.x - ends.a.x) * t;
    const y = ends.a.y + (ends.b.y - ends.a.y) * t;
    const label = `${refused ? "✕ " : ""}${n}`;
    const w = ctx.measureText(label).width + 8;
    ctx.fillStyle = surfaces.raised;
    ctx.strokeStyle = refused ? accents.refused : lineColours.line;
    ctx.lineWidth = 1;
    ctx.beginPath();
    ctx.roundRect(x - w / 2, y - 8, w, 16, 8);
    ctx.fill();
    ctx.stroke();
    ctx.fillStyle = refused ? accents.refused : text.fg;
    ctx.fillText(label, x, y);
  }
  // Hubs.
  for (const h of ["human", "system", "barre"] as Hub[]) {
    const r = hubRect(h, H);
    ctx.fillStyle = surfaces.panel;
    ctx.strokeStyle = sel && "node" in sel && sel.node === h ? accents.active : "#5d718c";
    ctx.lineWidth = sel && "node" in sel && sel.node === h ? 3 : 1.5;
    ctx.beginPath();
    if (h === "barre") ctx.roundRect(r.x, r.y, r.w, r.h, [0, 0, 14, 14]);
    else ctx.roundRect(r.x, r.y, r.w, r.h, 4);
    ctx.fill();
    ctx.stroke();
    ctx.fillStyle = text.fg;
    ctx.font = `600 12px ${SANS}`;
    ctx.fillText(h === "barre" ? "barre" : h, r.x + HUB_W / 2, r.y + HUB_H / 2 - (h === "barre" ? 6 : 0));
    if (h === "barre") {
      ctx.font = `10px ${SANS}`;
      ctx.fillStyle = text.muted;
      ctx.fillText("egress", r.x + HUB_W / 2, r.y + HUB_H / 2 + 8);
    }
  }
  // Agents: shape, light and a glyph with a word.
  for (const n of g.nodes.values()) {
    const r = agentRect(n);
    const c = stateColour[n.state];
    const selected = sel && "node" in sel && sel.node === n.id;
    ctx.save();
    if (n.state === "question") {
      ctx.shadowColor = accents.human;
      ctx.shadowBlur = 26;
    } else if (n.state === "blocked") {
      ctx.shadowColor = accents.blocked;
      ctx.shadowBlur = 10;
    } else if (n.state === "turn") {
      ctx.shadowColor = accents.active;
      ctx.shadowBlur = 6;
    }
    shape(ctx, n, r);
    ctx.fillStyle = n.state === "question" ? "#4a3510" : n.state === "blocked" ? "#2a1d44" : n.state === "turn" ? "#0f3342" : surfaces.panel;
    ctx.fill();
    ctx.restore();
    shape(ctx, n, r);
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
    ctx.font = `11px ${MONO}`;
    ctx.fillText(clip(ctx, n.ticket, NODE_W - 22), r.x + NODE_W / 2, r.y + 15);
    const word =
      n.state === "question" && n.question?.at !== undefined ? `? ${formatWait(Math.max(0, now - n.question.at))}` : `${STATE_WORD[n.state].glyph} ${n.state === "turn" ? "turn" : STATE_WORD[n.state].word}`;
    ctx.font = `600 10px ${SANS}`;
    ctx.fillStyle = n.state === "waiting" || n.state === "gone" ? text.muted : c;
    ctx.fillText(clip(ctx, word, NODE_W - 22), r.x + NODE_W / 2, r.y + 31);
    if (n.checkFailedAt !== undefined && n.checkFailedAt > now - REFUSAL_WINDOW_MS) {
      ctx.fillStyle = accents.refused;
      ctx.beginPath();
      ctx.arc(r.x + r.w - 4, r.y + 4, 8, 0, Math.PI * 2);
      ctx.fill();
      ctx.fillStyle = surfaces.void;
      ctx.font = `700 11px ${SANS}`;
      ctx.fillText("✕", r.x + r.w - 4, r.y + 4.5);
    }
  }
  // The keyboard's focus.
  if (focus) {
    const r = "node" in focus ? (focus.node === "human" || focus.node === "system" || focus.node === "barre" ? hubRect(focus.node, H) : (() => { const n = [...g.nodes.values()].find((x) => x.id === focus.node); return n ? agentRect(n) : undefined; })()) : undefined;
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

