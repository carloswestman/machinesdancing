// The graph's camera: which part of the world the fixed frame shows, and how it moves. Pure (no
// DOM): a camera is `{x, y, k}`, the world point at the frame's top-left corner and the zoom, so
// a world point `wx` is at `(wx - x) * k` in the frame, in CSS pixels. The frame never changes
// size with what is in it; the camera moves inside it. Everything is drawn at the zoomed scale
// every frame (text included), never as a stretched picture.

import { HUBS, HUB_H, HUB_W, hubPosition, placeRect, type AgentNode, type GraphStore, type Rect } from "./graph.ts";

export interface Cam {
  x: number;
  y: number;
  k: number;
}
export interface View {
  w: number;
  h: number;
}

/** Zoom is bounded: far enough out to hold 140 tickets (even in one narrow column), and 2× in. */
export const MIN_ZOOM = 0.08;
export const MAX_ZOOM = 2;
/** "Fit" never zooms below this (names stay readable; what doesn't fit is reached by the edge markers and Follow), nor above 100%. */
export const FIT_MIN = 0.5;
/** ...and small content is zoomed in to at most this much, so a few agents fill the frame. */
export const FIT_MAX = 1.6;
/** Detail follows zoom: below this an agent is a dot (and its glyph if it needs the human)... */
export const NAME_ZOOM = 0.5;
/** ...from here to FULL_ZOOM its name in a small box, and from FULL_ZOOM the whole node (text at 11 px and over). */
export const FULL_ZOOM = 0.95;
export type Detail = "dot" | "name" | "full";
export const detailAt = (k: number): Detail => (k < NAME_ZOOM ? "dot" : k < FULL_ZOOM ? "name" : "full");

export const EASE_MS = 650;
export const KEY_EASE_MS = 220;
/** How often Follow looks again at where things happen (ms). */
export const FOLLOW_MS = 900;
/** The pixels a drag must travel before it is a pan and not a click. */
export const DRAG_PX = 4;

export const clampZoom = (k: number) => Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, k));

export function toScreen(c: Cam, wx: number, wy: number): { x: number; y: number } {
  return { x: (wx - c.x) * c.k, y: (wy - c.y) * c.k };
}
export function toWorld(c: Cam, sx: number, sy: number): { x: number; y: number } {
  return { x: sx / c.k + c.x, y: sy / c.k + c.y };
}

/** The camera zoomed to `k` so the world point under the screen point (px, py) stays under it. */
export function zoomAt(c: Cam, k: number, px: number, py: number): Cam {
  k = clampZoom(k);
  const w = toWorld(c, px, py);
  return { k, x: w.x - px / k, y: w.y - py / k };
}

/** What the world holds: the hubs and every agent. */
export function bounds(g: GraphStore): Rect {
  let x0 = Infinity;
  let y0 = Infinity;
  let x1 = -Infinity;
  let y1 = -Infinity;
  const add = (r: Rect) => {
    x0 = Math.min(x0, r.x);
    y0 = Math.min(y0, r.y);
    x1 = Math.max(x1, r.x + r.w);
    y1 = Math.max(y1, r.y + r.h);
  };
  for (const h of HUBS) add({ ...hubPosition(h, g.cols || 1, g.compact), w: HUB_W, h: HUB_H });
  for (const n of g.nodes.values()) add(placeRect(n));
  return { x: x0, y: y0, w: x1 - x0, h: y1 - y0 };
}

/** The camera kept so the content can't leave the frame altogether. */
export function clampCam(c: Cam, b: Rect, v: View): Cam {
  const k = clampZoom(c.k);
  const vw = v.w / k;
  const vh = v.h / k;
  const slack = 40 / k;
  return {
    k,
    x: Math.min(b.x + b.w - slack, Math.max(b.x - vw + slack, c.x)),
    y: Math.min(b.y + b.h - slack, Math.max(b.y - vh + slack, c.y)),
  };
}

const MARGIN = 16;

/**
 * Where "Fit" puts the camera: everything in the frame at up to 100% and down to FIT_MIN, the top
 * of the content at the frame's top, so a new row of agents adds at the bottom. When even FIT_MIN
 * doesn't hold it all, the top of the content is shown (the agents that need the human are placed
 * first), or, when following, the stretch around `focus`.
 */
export function fitTarget(g: GraphStore, v: View, focus?: { x: number; y: number }): Cam {
  const b = bounds(g);
  const kFit = Math.min(FIT_MAX, v.w / b.w, (v.h - 2 * MARGIN) / b.h);
  const k = Math.max(FIT_MIN, kFit);
  const x = b.x + b.w / 2 - v.w / 2 / k;
  let y = b.y - MARGIN / k;
  // Small content is centred in the frame; content that fills it starts at the top.
  if (b.h * k <= v.h - 2 * MARGIN) y = b.y + b.h / 2 - v.h / 2 / k;
  if (focus && b.h * k > v.h - 2 * MARGIN) y = Math.min(b.y + b.h + MARGIN / k - v.h / k, Math.max(y, focus.y - v.h / 2 / k));
  return clampCam({ x, y, k }, b, v);
}

/** Whether two cameras are the same to within `px` pixels and `zr` of zoom. */
const same = (a: Cam, b: Cam, px = 0.5, zr = 0.002) => Math.abs(a.x - b.x) * a.k < px && Math.abs(a.y - b.y) * a.k < px && Math.abs(a.k / b.k - 1) < zr;

const easeInOut = (t: number) => (t < 0.5 ? 4 * t * t * t : 1 - (-2 * t + 2) ** 3 / 2);

/** Between two cameras: the middle of the view and the log of the zoom move evenly, so a zoom doesn't swing. */
function between(a: Cam, b: Cam, t: number, v: View): Cam {
  const k = a.k * (b.k / a.k) ** t;
  const cx = (a.x + v.w / 2 / a.k) * (1 - t) + (b.x + v.w / 2 / b.k) * t;
  const cy = (a.y + v.h / 2 / a.k) * (1 - t) + (b.y + v.h / 2 / b.k) * t;
  return { k, x: cx - v.w / 2 / k, y: cy - v.h / 2 / k };
}

export class Camera {
  c: Cam = { x: 0, y: 0, k: 1 };
  /** `fit`: the camera keeps the content in the frame as it grows. `free`: it stays where the human, or a jump, put it. */
  mode: "fit" | "free" = "fit";
  /** Set when the human chose Follow on or off; unset means the page's default (on in a replay). */
  userFollow?: boolean;
  private anim?: { from: Cam; to: Cam; t0: number; ms: number };
  /** Whether the move under way is the human's (drawn at every frame) and not Fit's or Follow's (drawn at 30 a second). */
  byHuman = false;
  /** Bumps on every change, so the canvas knows to redraw and the zoom label to say it. */
  version = 0;

  get moving(): boolean {
    return !!this.anim;
  }
  get target(): Cam {
    return this.anim?.to ?? this.c;
  }
  follows(replay: boolean): boolean {
    return this.userFollow ?? replay;
  }

  /** Back to the start: the page's default, fitting. */
  reset() {
    this.c = { x: 0, y: 0, k: 1 };
    this.mode = "fit";
    this.userFollow = undefined;
    this.anim = undefined;
    this.version++;
  }

  /**
   * Moves to `to`: eased over `ms`, or at once when `animate` is off (reduced motion). `loose`: a
   * move of Fit or Follow, which is not worth starting for a few pixels (a row of agents more or
   * less would keep the camera forever on its way).
   */
  ease(to: Cam, now: number, animate: boolean, ms = EASE_MS, loose = false) {
    if (loose ? same(to, this.target, 16, 0.03) : same(to, this.target)) return;
    this.byHuman = false;
    if (!animate || ms <= 0) {
      this.c = to;
      this.anim = undefined;
    } else this.anim = { from: { ...this.c }, to, t0: now, ms };
    this.version++;
  }

  /** Advances the ease. Returns whether the camera changed. */
  step(now: number, v: View): boolean {
    const a = this.anim;
    if (!a) return false;
    const t = (now - a.t0) / a.ms;
    if (t >= 1) {
      this.c = a.to;
      this.anim = undefined;
    } else this.c = between(a.from, a.to, easeInOut(Math.max(0, t)), v);
    this.version++;
    return true;
  }

  /** The human moved the camera (a drag, a pinch, the wheel, the keys): it stays where they put it, and Follow goes off. */
  human(c: Cam, b: Rect, v: View) {
    this.mode = "free";
    this.userFollow = false;
    this.anim = undefined;
    this.byHuman = true;
    this.c = clampCam(c, b, v);
    this.version++;
  }
}

/** Whether a world rectangle is at least partly in the frame. */
export function seen(c: Cam, r: Rect, v: View, pad = 0): boolean {
  const x = (r.x - c.x) * c.k;
  const y = (r.y - c.y) * c.k;
  return x + r.w * c.k >= -pad && y + r.h * c.k >= -pad && x <= v.w + pad && y <= v.h + pad;
}

/** The camera moved the least that shows `r` whole, with a margin. */
export function reveal(c: Cam, r: Rect, v: View, margin = 28): Cam {
  const vw = v.w / c.k;
  const vh = v.h / c.k;
  const m = margin / c.k;
  let { x, y } = c;
  if (r.w + 2 * m > vw) x = r.x + r.w / 2 - vw / 2;
  else if (r.x - m < x) x = r.x - m;
  else if (r.x + r.w + m > x + vw) x = r.x + r.w + m - vw;
  if (r.h + 2 * m > vh) y = r.y + r.h / 2 - vh / 2;
  else if (r.y - m < y) y = r.y - m;
  else if (r.y + r.h + m > y + vh) y = r.y + r.h + m - vh;
  return { ...c, x, y };
}

export type Side = "above" | "below" | "left" | "right";
export interface Hidden {
  count: number;
  /** The agent to go to: the one that needs the human most, then the nearest. */
  first?: AgentNode;
}

/** The agents the frame doesn't show, by the side they are on. */
export function hidden(g: GraphStore, c: Cam, v: View): Record<Side, Hidden> {
  const out: Record<Side, Hidden> = { above: { count: 0 }, below: { count: 0 }, left: { count: 0 }, right: { count: 0 } };
  const best = new Map<Side, number>();
  const need = g.needs();
  for (const n of g.nodes.values()) {
    const r = g.nodeRect(n);
    if (seen(c, r, v)) continue;
    const y = (r.y - c.y) * c.k;
    const x = (r.x - c.x) * c.k;
    const side: Side = y + r.h * c.k < 0 ? "above" : y > v.h ? "below" : x + r.w * c.k < 0 ? "left" : "right";
    out[side].count++;
    const dist = side === "above" ? -(y + r.h * c.k) : side === "below" ? y - v.h : side === "left" ? -(x + r.w * c.k) : x - v.w;
    const weight = need.get(n.vm) === "question" ? 0 : need.get(n.vm) === "review" ? 1 : need.get(n.vm) === "blocked" ? 2 : need.get(n.vm) === "refused" ? 3 : 4;
    const score = weight * 1e6 + dist;
    if (score < (best.get(side) ?? Infinity)) {
      best.set(side, score);
      out[side].first = n;
    }
  }
  return out;
}

/**
 * Where things are happening, for Follow: the middle of the agents named by the latest lines, or,
 * when no line names one, the agent that needs the human most.
 */
export function focusPoint(g: GraphStore): { x: number; y: number } | undefined {
  const recent = [...g.nodes.values()].filter((n) => n.heardAt !== undefined).sort((a, b) => (b.heardAt ?? 0) - (a.heardAt ?? 0)).slice(0, 3);
  const pick = recent.length ? recent : g.ordered().slice(0, 1).filter((n) => g.needs().has(n.vm));
  if (!pick.length) return undefined;
  let x = 0;
  let y = 0;
  for (const n of pick) {
    const r = g.nodeRect(n);
    x += r.x + r.w / 2;
    y += r.y + r.h / 2;
  }
  return { x: x / pick.length, y: y / pick.length };
}
