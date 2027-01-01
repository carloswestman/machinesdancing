// The live graph's data: what the canvas draws and the list says. Pure (no DOM), fed one line at
// a time, `{source, id, event}`, whether the line came from the live stream or from a replay, and
// told nothing else; in a replay it also keeps what the panel shows (a ticket's messages and
// events, a VM's egress), so a replay never reads the live instance. Positions are in the graph's
// CSS pixels (the graph is as wide as its container), and a node keeps its place for as long as it exists.

import { roleHex } from "./roleColor.ts";
import { MILESTONE_EVENTS, milestoneOf, recentMilestones, barreReason, barreTarget, isDnsRefusal, isRefused, LookupRefusals, refsUrl, taskUrl, ulidTime, waitOf, wakeFailingOf, type Agent, type Message, type Milestone, type Ticket, type TicketEvent } from "./model.ts";
import type { ReplayLine } from "./replay.ts";
import { Camera, NAME_ZOOM } from "./camera.ts";

export type Hub = "human" | "system" | "barre";
export const HUBS: Hub[] = ["human", "system", "barre"];

/** What a hub is called where it is shown. The ids stay `human`, `system` and `barre`: only the words change. */
export function hubLabel(h: Hub): string {
  return h === "system" ? "regisseur (control plane)" : h === "barre" ? "barre (egress)" : h;
}

/** The hub's name and, under it on the canvas, what it is. */
export function hubLines(h: Hub): [string, string?] {
  return h === "system" ? ["regisseur", "control plane"] : h === "barre" ? ["barre", "egress"] : [h];
}

/** The role a lead is taken to have while the instance's roles aren't known (the conventional name). */
export const LEAD_ROLE = "lead";

/** What the graph knows of the instance's roles (regisseur's `choices`): which deliver messages. */
export interface RoleChoices {
  roles: { role: string; delivers?: string; color?: string | null }[];
}

/** Whether a role is a lead's: it delivers messages, a conversation and not a pull request. By the role's delivery, never its name, once the instance's roles are known; until then, by the name `lead`. */
export function isLeadRole(role: string, c?: RoleChoices): boolean {
  const known = c?.roles.find((r) => r.role === role);
  return known ? known.delivers === "messages" : role === LEAD_ROLE;
}

/** How an agent is drawn beyond its state: a lead has a second outline, inside the first, and its role's own name as a tag; every role has its quiet colour, the outline of a thin ring round the node (the state's accents keep their own meanings inside it). */
export function agentLook(n: { role: string }, c?: RoleChoices): { doubleOutline: boolean; tag?: string; color: string } {
  const color = roleHex(n.role, c);
  return isLeadRole(n.role, c) ? { doubleOutline: true, tag: n.role, color } : { doubleOutline: false, color };
}
/** What an agent node shows. `turn`: in a turn. `waiting`: between turns, or its work in review. */
export type AgentState = "turn" | "waiting" | "blocked" | "question" | "review" | "gone";

/** A pull request an agent waits on the human to review. */
export interface ReviewWait {
  /** The id of its ready-for-review. */
  id: string;
  /** When it was sent (ms), if known. */
  at?: number;
  pull_request?: string;
}

export interface Question {
  id: string;
  /** When it was asked (ms), if known. */
  at?: number;
  text: string;
}

export interface Refusal {
  /** Time (ms) in the clock of the lines. */
  at: number;
  kind: "mime" | "barre" | "check";
  vm: string;
  ticket?: string;
  text: string;
  /** The edge it happened on, or empty for a node (a failed check). */
  edge?: string;
  /** For a mime refusal: who sent it, so the mark is where it stopped. */
  dir?: "out" | "in";
}

export interface AgentNode {
  id: string;
  vm: string;
  ticket: string;
  role: string;
  state: AgentState;
  reason?: string;
  /** Set while its VM is parked: when (ms) and why (the policy key). Beside its state, not instead of it: a parked agent can still wait on the human. */
  parked?: { since?: number; reason?: string };
  /** Set while its wake keeps failing: since when (ms) and the last error. Beside its state too: it can still wait on the human. */
  wakeFailing?: { since?: number; error: string };
  question?: Question;
  review?: ReviewWait;
  turns: number;
  tokens: number;
  slot: number;
  /** Its place (where it is going). */
  x: number;
  y: number;
  /** Where it is drawn: its place, or on its way there when the columns changed. */
  rx: number;
  ry: number;
  moveFrom?: { x: number; y: number };
  movedAt?: number;
  /** Set when a check failed, until it is old. */
  checkFailedAt?: number;
  born: number;
  /** For a transition: the state it came from and when it changed (the motion clock, ms). */
  prev?: AgentState;
  changedAt?: number;
  /** When the node appeared (the motion clock), for its fade in. */
  appearedAt?: number;
  /** Known only from lines that name it (the record never spawned it): it leaves after IDLE_MS with none (in the time of the lines). */
  inferred?: boolean;
  /** The time (ms, of the lines) of the latest line that named it. */
  heardAt?: number;
}

/** An agent known only from lines, and not named by one for this long (the time watched), is dropped. */
export const IDLE_MS = 30 * 60_000;

/** A message on its way along an edge, for as long as it takes (the motion clock, ms). */
export interface Flight {
  edge: string;
  vm: string;
  hub: Hub;
  /** `out`: from the agent to the hub; `in`: from the hub to the agent. */
  dir: "out" | "in";
  start: number;
  /** A refused message stops at this fraction of the way from its sender, and stays as a mark. */
  stopAt?: number;
  /** Set when a refused one has stopped and its mark is drawn. */
  landed?: boolean;
}

/** An agent that was removed, fading for a moment. */
export interface Leaving {
  node: AgentNode;
  at: number;
}

/** How far from its sender a refused message gets before it stops. */
export const REFUSED_AT = 0.8;
export const FLIGHT_MS = 1000;
export const MAX_FLIGHTS = 80;
export const FADE_MS = 450;
export const TRANSITION_MS = 300;
export const HEAT_HALF_MS = 4000;

export interface Edge {
  id: string;
  vm: string;
  hub: Hub;
  /** Times (ms) of the messages in the recent window. */
  times: number[];
  /** Times (ms) of the refused ones among them: the same window. */
  refusedTimes: number[];
  lastRefusal?: Refusal;
  /** How much traffic there is right now (it decays with the motion clock), for the edge's glow. */
  heat: number;
  heatAt: number;
}

/**
 * What an edge says of its recent messages: those that went through, then the refusals (only while
 * the refusal's mark lasts), as "11 · ✕1". `allRefused`: none went through, so the line may be red.
 */
export function edgeParts(passed: number, refused: number, marked: boolean): { passed: string; refused: string; allRefused: boolean } {
  const r = marked && refused > 0;
  return { passed: String(passed), refused: r ? ` · ✕${refused}` : "", allRefused: r && passed === 0 };
}

export const NODE_W = 132;
export const NODE_H = 46;
export const HUB_W = 84;
export const HUB_H = 46;
const PITCH_X = 148;
const PITCH_Y = 62;
export const EDGE_WINDOW_MS = 10 * 60_000;
export const REFUSAL_WINDOW_MS = 15 * 60_000;
const MAX_REFUSALS = 200;
const MAX_KEPT = 400;
/** Lines of barre's kept per VM: what the egress table counts after the record's counts. */
const MAX_EGRESS = 5000;
/** Below this frame width the hubs go in a row along the top and the grid takes the whole width. */
export const COMPACT = 640;
const SIDE = HUB_W + 40;
const TOP = 84;
/** Plan for at least this many agents when choosing the first columns (a page that starts empty). */
const PLANNED = 12;
/** The columns change only when another count makes Fit this much bigger (so it doesn't flip back and forth). */
const HYSTERESIS = 1.15;
export const MOVE_MS = 600;
/** More lines than this within 100 ms are a bulk (a seek): nothing eases then. */
const BURST = 60;

/**
 * The world, for a grid of `cols` columns. It is as wide as the grid and the hubs around it
 * (human on its left, system on its right, barre over it; in a row along the top when the frame is
 * compact): the world is the grid's, not the frame's, and the camera fits it to the frame.
 */
export function layout(cols: number, compact: boolean): { x0: number; top: number; width: number } {
  const margin = compact ? 8 : SIDE;
  const grid = (cols - 1) * PITCH_X + NODE_W;
  return { x0: margin, top: TOP, width: grid + 2 * margin };
}

export function slotPosition(slot: number, cols: number, compact: boolean): { x: number; y: number } {
  const { x0, top } = layout(cols, compact);
  return { x: x0 + (slot % cols) * PITCH_X, y: top + Math.floor(slot / cols) * PITCH_Y };
}

/** The height of the world for `slots` places in `cols` columns. */
export function worldHeight(slots: number, cols: number): number {
  return TOP + Math.ceil(Math.max(1, slots) / cols) * PITCH_Y + 12;
}

/** How much of the frame the grid fills at Fit (the zoom, 1 at most): what the choice of columns is judged by. */
export function fitZoom(cols: number, slots: number, view: { w: number; h: number }, compact: boolean): number {
  return Math.min(1, view.w / layout(cols, compact).width, view.h / worldHeight(slots, cols));
}

/** The columns that make the grid fill the frame best for `slots` places (more columns on a tie: the shape of a window is wide). */
export function bestCols(slots: number, view: { w: number; h: number }, compact: boolean): number {
  let best = 1;
  let bestK = -1;
  for (let c = 1; c <= Math.max(1, slots); c++) {
    const k = fitZoom(c, slots, view, compact);
    if (k >= bestK - 1e-9) [best, bestK] = [c, k];
  }
  return best;
}

export function hubPosition(h: Hub, cols: number, compact: boolean): { x: number; y: number } {
  const width = layout(cols, compact).width;
  if (compact) return { x: h === "human" ? 8 : h === "system" ? width - HUB_W - 8 : (width - HUB_W) / 2, y: 12 };
  return h === "human" ? { x: 8, y: 150 } : h === "system" ? { x: width - HUB_W - 8, y: 150 } : { x: (width - HUB_W) / 2, y: 12 };
}

export const edgeId = (vm: string, hub: Hub) => `${vm}|${hub}`;
export const nodeId = (vm: string) => `agent:${vm}`;

interface TicketRec {
  id: string;
  title?: string;
  state?: string;
  reason?: string;
  pull_request?: string;
  messages: Message[];
  events: TicketEvent[];
}

/** An item of "what needs the human", in the order of weight. */
export interface Attention {
  kind: "question" | "review" | "blocked" | "wake-failing" | "refused";
  /** What it's on: an agent node or an edge. */
  target: { node: string } | { edge: string };
  ticket?: string;
  vm?: string;
  text: string;
  /** For a question: how long it has waited (ms), if known. */
  waited?: number;
  at?: number;
  /** For a review: its pull request, and whether a lead proposed a review of the ticket. */
  pull_request?: string;
  proposed?: boolean;
}

export interface BarreLine {
  id?: string;
  vm?: string;
  name?: string;
  port?: number;
  decision?: string;
  reason?: string;
  dest?: string;
  sni?: string;
  host?: string;
  [k: string]: unknown;
}

export const isBarreRefusal = (e: BarreLine) => (e.decision !== undefined && e.decision !== "allow") || isDnsRefusal(e);

const str = (v: unknown): string => (typeof v === "string" ? v : v == null ? "" : String(v));
/** The VM of an agent endpoint, `ROLE:VM` (a worker, a lead): the hubs have no colon. */
export const vmOf = (s: string) => (/^[a-z0-9][a-z0-9-]*:./.test(s) ? s.slice(s.indexOf(":") + 1) : undefined);

export class GraphStore {
  nodes = new Map<string, AgentNode>();
  edges = new Map<string, Edge>();
  refusals: Refusal[] = [];
  /** Bumps on every change: the canvas redraws when it moves, the list when it's been still for a moment. */
  version = 0;
  /** Bumps when the set of nodes or edges changes. */
  structure = 0;
  lines = 0;
  /** The time (ms) of the latest line. */
  lastAt = 0;
  /** Messages in flight, oldest first, at most MAX_FLIGHTS. Only kept while `animate` is on. */
  flights: Flight[] = [];
  leaving: Leaving[] = [];
  /** Until when (motion clock) some node is changing state or arriving. */
  stirUntil = 0;
  get stirring(): boolean {
    return this.clock() < this.stirUntil;
  }
  /** Whether motion is drawn: off for `prefers-reduced-motion` and in the flat fallback. Then lines only bump counts. */
  animate = true;
  /** Set when frames come a little slow: the trails and the pulse (the dearest touches) are dropped, before the flat fallback drops the rest. */
  lite = false;
  /** Set while the human drags the time bar, or lines are applied in bulk: nothing travels, states just change. */
  still = false;
  private get moves(): boolean {
    return this.animate && !this.still;
  }
  /** The clock of motion (ms): wall time, not the lines' (a replay runs faster than the wall). */
  clock: () => number = () => (typeof performance !== "undefined" ? performance.now() : Date.now());
  private slots = new Set<number>();
  private removed = new Set<string>();
  private synced = false;
  private tickets = new Map<string, TicketRec>();
  /** The milestones of the lines seen (in a live page and in a replay), for Recent. */
  private milestones: Milestone[] = [];
  /** The last 8 milestones up to the moment watched (or `now`), newest first. */
  recent(now = this.now()): Milestone[] {
    return recentMilestones(this.milestones, Math.min(now, this.watched ?? now));
  }
  private vmTicket = new Map<string, string>();
  /** The URLs of the ticket files a lead sent a `propose-review` on: whole, as two work repos can share a ticket id. */
  private proposedReviews = new Set<string>();
  /** The instance's work repo, from regisseur's list: what a ticket's file URL starts with. Kept over a reset. */
  private work?: string;
  /** The ticket a VM works on, when known (its node's, or the last one seen for it). */
  ticketOfVm(vm: string): string | undefined {
    return this.nodes.get(vm)?.ticket ?? this.vmTicket.get(vm);
  }
  private egress = new Map<string, BarreLine[]>();
  private lookups = new LookupRefusals();
  private hubMessages: Record<"human" | "system", Message[]> = { human: [], system: [] };
  private listeners = new Set<() => void>();
  /** `replay`: keep what the panel shows, and tell time by the lines, not by the clock. Also on while the time bar shows a moment of the past. */
  replay: boolean;
  /** The moment the time bar is at (ms), while it shows the past: the time the page tells then. */
  watched?: number;
  private lastList?: Ticket[];
  /** The instance's roles, from regisseur's list, for telling a lead by what its role delivers. Kept over a reset. */
  choices?: RoleChoices;
  /** Sets the instance's roles; the canvas redraws if they change what is drawn. */
  setChoices(c: RoleChoices | undefined) {
    const key = (x?: RoleChoices) => JSON.stringify(x?.roles.map((r) => [r.role, r.delivers, r.color]));
    if (key(c) === key(this.choices)) return;
    this.choices = c;
    this.changed(true);
  }
  /** How a node is drawn, by its role's delivery. */
  look(n: { role: string }) {
    return agentLook(n, this.choices);
  }
  constructor(replay = false) {
    this.replay = replay;
  }

  /** Forgets every line and starts again, as a live page (it asks the instance's list again) or as a watch of the past. */
  reset(replay: boolean) {
    this.nodes.clear();
    this.edges.clear();
    this.refusals = [];
    this.lines = 0;
    this.lastAt = 0;
    this.flights = [];
    this.leaving = [];
    this.stirUntil = 0;
    this.slots.clear();
    this.removed.clear();
    this.synced = false;
    this.tickets.clear();
    this.milestones = [];
    this.vmTicket.clear();
    this.proposedReviews.clear();
    this.egress.clear();
    this.lookups = new LookupRefusals();
    this.hubMessages = { human: [], system: [] };
    this.replay = replay;
    this.watched = undefined;
    this.lastIdleCheck = 0;
    this.camera.reset();
    this.cols = 0;
    this.hubFrom = undefined;
    this.hubT = 1;
    this.relayout();
    this.changed(true);
    if (!replay && this.lastList) this.syncTickets(this.lastList);
  }

  /** The time bar's moment (ms) while it shows the past. */
  setTime(ms: number) {
    this.watched = ms;
    this.forgetIdle(ms);
    this.changed();
  }

  onChange = (f: () => void) => {
    this.listeners.add(f);
    return () => void this.listeners.delete(f);
  };
  private changed(structure = false) {
    this.version++;
    if (structure) this.structure++;
    this.listeners.forEach((f) => f());
  }

  /** The time the page tells: the clock in a live page, the lines' own in a replay. */
  now(): number {
    return this.replay ? this.watched ?? this.lastAt : Date.now();
  }

  /** The frame's size: what the camera looks through, the window's and never the agents'. */
  view = { w: 900, h: 560 };
  /** The grid's columns (chosen by the number of agents and the shape of the frame) and whether the frame is compact. */
  cols = 0;
  compact = false;
  /** Where the camera is: kept with the store, so it is kept for as long as the page is. */
  camera = new Camera();
  /** The hubs ease to their places when the columns change: from where they were, and how far on (0 to 1). */
  private hubFrom?: Record<Hub, { x: number; y: number }>;
  private hubAt = 0;
  hubT = 1;
  private burstAt = 0;
  private burstN = 0;
  private slotsUsed(): number {
    return this.slots.size ? Math.max(...this.slots) + 1 : 0;
  }
  /**
   * The columns follow the number of places in use and the frame's shape, so Fit fills the frame.
   * They change only when another count is 15% better for it; agents keep their order (their place
   * number) and ease to where it puts them.
   */
  private relayout() {
    const slots = Math.max(PLANNED, this.slotsUsed());
    const want = bestCols(slots, this.view, this.compact);
    const first = this.cols === 0;
    if (!first && want !== this.cols && fitZoom(want, slots, this.view, this.compact) < fitZoom(this.cols, slots, this.view, this.compact) * HYSTERESIS) return;
    if (!first && want === this.cols) return;
    const at = this.clock();
    // Agents ease to their new places, but not when lines are being applied in bulk (a jump of the time bar, the page's first lines): then they are there.
    const eases = this.animate && !this.still && this.burstN < BURST;
    if (!first && eases) {
      this.hubFrom = { human: this.hubShown("human"), system: this.hubShown("system"), barre: this.hubShown("barre") };
      this.hubAt = at;
      this.hubT = 0;
    }
    this.cols = want;
    for (const n of this.nodes.values()) {
      const to = slotPosition(n.slot, want, this.compact);
      if (!first && eases && (to.x !== n.x || to.y !== n.y)) {
        n.moveFrom = { x: n.rx, y: n.ry };
        n.movedAt = at;
      } else n.rx = to.x, (n.ry = to.y), (n.moveFrom = n.movedAt = undefined);
      n.x = to.x;
      n.y = to.y;
    }
    this.changed(true);
  }
  /** The frame's size changed: the columns are chosen again (a node keeps its slot). */
  setView(w: number, h: number) {
    w = Math.max(200, Math.round(w));
    h = Math.max(100, Math.round(h));
    const compact = w < COMPACT;
    if (w === this.view.w && h === this.view.h && compact === this.compact && this.cols) return;
    this.view = { w, h };
    if (compact !== this.compact) {
      this.compact = compact;
      this.cols = 0; // the hubs' places and the margins differ: a fresh choice
    }
    this.relayout();
  }
  /** Advances the easing of agents and hubs to their places. Returns whether anything is still on its way. */
  stepMoves(clock = this.clock()): boolean {
    let moving = false;
    for (const n of this.nodes.values()) {
      if (n.movedAt === undefined || !n.moveFrom) continue;
      const t = (clock - n.movedAt) / MOVE_MS;
      if (t >= 1 || !this.animate) {
        n.rx = n.x;
        n.ry = n.y;
        n.moveFrom = n.movedAt = undefined;
      } else {
        const e = t < 0 ? 0 : t * t * (3 - 2 * t);
        n.rx = n.moveFrom.x + (n.x - n.moveFrom.x) * e;
        n.ry = n.moveFrom.y + (n.y - n.moveFrom.y) * e;
        moving = true;
      }
    }
    if (this.hubFrom) {
      const t = (clock - this.hubAt) / MOVE_MS;
      if (t >= 1 || !this.animate) {
        this.hubT = 1;
        this.hubFrom = undefined;
      } else {
        this.hubT = t < 0 ? 0 : t * t * (3 - 2 * t);
        moving = true;
      }
    }
    return moving;
  }
  /** Where a hub is drawn now. */
  hubShown(h: Hub): { x: number; y: number } {
    const to = hubPosition(h, this.cols || 1, this.compact);
    const from = this.hubFrom?.[h];
    return from ? { x: from.x + (to.x - from.x) * this.hubT, y: from.y + (to.y - from.y) * this.hubT } : to;
  }
  nodeRect(n: AgentNode): Rect {
    return agentRect(n);
  }
  hubRects(): Rect[] {
    return HUBS.map((h) => hubRect(this, h));
  }

  private needsAt = { version: -1, at: 0, map: new Map<string, "question" | "review" | "blocked" | "refused">() };
  /** The agents that need the human and why, by weight (kept for a second: every frame asks). */
  needs(now = this.now()): Map<string, "question" | "review" | "blocked" | "refused"> {
    const c = this.needsAt;
    if (c.version === this.version && Math.abs(now - c.at) < 1000) return c.map;
    const m = new Map<string, "question" | "review" | "blocked" | "refused">();
    for (const f of this.refusals) if (this.marked(f, now) && this.nodes.has(f.vm)) m.set(f.vm, "refused");
    for (const n of this.nodes.values()) {
      if (n.state === "question" && n.question) m.set(n.vm, "question");
      else if (n.state === "review" && n.review) m.set(n.vm, "review");
      else if (n.state === "blocked") m.set(n.vm, "blocked");
      else if (this.nodeRefusal(n, now)) m.set(n.vm, "refused");
    }
    this.needsAt = { version: this.version, at: now, map: m };
    return m;
  }

  private rec(id: string): TicketRec {
    let r = this.tickets.get(id);
    if (!r) this.tickets.set(id, (r = { id, messages: [], events: [] }));
    return r;
  }

  private spawn(vm: string, ticket: string, role: string, now: number): AgentNode {
    let slot = 0;
    while (this.slots.has(slot)) slot++;
    this.slots.add(slot);
    if (!this.cols) this.relayout();
    const at = slotPosition(slot, this.cols || 1, this.compact);
    const n: AgentNode = { id: nodeId(vm), vm, ticket, role, state: "waiting", turns: 0, tokens: 0, slot, ...at, rx: at.x, ry: at.y, born: now };
    if (this.moves) this.stirUntil = (n.appearedAt = this.clock()) + FADE_MS;
    this.removed.delete(vm);
    this.nodes.set(vm, n);
    if (ticket) {
      this.vmTicket.set(vm, ticket);
      this.rec(ticket);
    }
    this.edge(vm, "system");
    this.relayout();
    this.changed(true);
    return n;
  }

  /**
   * An agent a line names that the graph hasn't been told about (it started before the page's
   * first line, or the record has no regisseur events): its node, its ticket unknown (empty)
   * until a line names it. Never one that was removed.
   */
  private ensure(vm: string, at: number, role?: string): AgentNode | undefined {
    const n = this.nodes.get(vm);
    // A node made by inference takes its role from what names it; agent.spawned and the ticket list still win.
    if (n?.inferred && role) n.role = role;
    if (n || this.removed.has(vm)) return n;
    const made = this.spawn(vm, "", role || "worker", at);
    made.inferred = true;
    return made;
  }

  /** A line (or the list) names the ticket an agent of unknown ticket works on. */
  private learn(n: AgentNode, ticket: string) {
    if (!ticket || n.ticket) return;
    n.ticket = ticket;
    this.vmTicket.set(n.vm, ticket);
    this.rec(ticket);
  }

  /** A change of state: it transitions (when motion is on) rather than jumps. */
  private to(n: AgentNode, state: AgentState) {
    if (n.state === state) return;
    if (this.moves) {
      n.prev = n.state;
      n.changedAt = this.clock();
      this.stirUntil = n.changedAt + TRANSITION_MS;
    }
    n.state = state;
  }

  /** The motion's own state is dropped (motion went off). */
  stopMotion() {
    this.flights = [];
    this.leaving = [];
    for (const n of this.nodes.values()) n.prev = n.changedAt = n.appearedAt = undefined;
  }

  private fly(e: Edge, dir: "out" | "in", stopAt?: number) {
    if (!this.moves) return;
    const t = this.clock();
    while (this.flights.length && (t - this.flights[0].start > FLIGHT_MS || this.flights.length >= MAX_FLIGHTS)) this.flights.shift();
    this.flights.push({ edge: e.id, vm: e.vm, hub: e.hub, dir, start: t, stopAt });
  }

  /** `forget`: the agent isn't barred from coming back (it went quiet; it wasn't removed). */
  private remove(vm: string, forget = false) {
    const n = this.nodes.get(vm);
    if (!n) return;
    this.slots.delete(n.slot);
    this.nodes.delete(vm);
    this.relayout();
    if (!forget) this.removed.add(vm);
    if (this.moves) {
      const t = this.clock();
      this.leaving = this.leaving.filter((l) => t - l.at < FADE_MS);
      this.leaving.push({ node: n, at: t });
    }
    for (const h of HUBS) this.edges.delete(edgeId(vm, h));
    this.changed(true);
  }

  private edge(vm: string, hub: Hub): Edge {
    const k = edgeId(vm, hub);
    let e = this.edges.get(k);
    if (!e) {
      this.edges.set(k, (e = { id: k, vm, hub, times: [], refusedTimes: [], heat: 0, heatAt: 0 }));
      this.structure++;
    }
    return e;
  }

  private refuse(r: Refusal) {
    this.refusals.unshift(r);
    if (this.refusals.length > MAX_REFUSALS) this.refusals.length = MAX_REFUSALS;
  }

  /** Recent messages on an edge, as of `now`. */
  count(e: Edge, now = this.now()): number {
    let n = 0;
    for (const t of e.times) if (t > now - EDGE_WINDOW_MS) n++;
    return n;
  }

  /** Recent messages on an edge, apart: what went through, and what was refused (the same window as `count`). */
  counts(e: Edge, now = this.now()): { passed: number; refused: number } {
    let refused = 0;
    for (const t of e.refusedTimes) if (t > now - EDGE_WINDOW_MS) refused++;
    return { passed: Math.max(0, this.count(e, now) - refused), refused };
  }

  /** The refusal still worth marking on an edge or node: recent. */
  marked(r: Refusal | undefined, now = this.now()): boolean {
    return !!r && r.at > now - REFUSAL_WINDOW_MS;
  }

  nodeRefusal(n: AgentNode, now = this.now()): boolean {
    return n.checkFailedAt !== undefined && n.checkFailedAt > now - REFUSAL_WINDOW_MS;
  }

  private traffic(vm: string, hub: Hub, at: number, refusal?: Refusal, fly?: "out" | "in") {
    if (!this.nodes.has(vm)) return;
    const e = this.edge(vm, hub);
    if (this.moves) {
      const t = this.clock();
      e.heat = Math.min(6, e.heat * 0.5 ** ((t - e.heatAt) / HEAT_HALF_MS) + 1);
      e.heatAt = t;
    }
    if (fly) this.fly(e, fly, refusal ? REFUSED_AT : undefined);
    e.times.push(at);
    while (e.times.length && e.times[0] <= at - EDGE_WINDOW_MS) e.times.shift();
    if (refusal) {
      e.refusedTimes.push(at);
      e.lastRefusal = refusal;
    }
    while (e.refusedTimes.length && e.refusedTimes[0] <= at - EDGE_WINDOW_MS) e.refusedTimes.shift();
  }

  /** One line, from the stream or a replay. */
  apply(l: ReplayLine) {
    this.lines++;
    const c = this.clock();
    if (c - this.burstAt > 100) [this.burstAt, this.burstN] = [c, 0];
    this.burstN++;
    const e = l.event;
    const at = Date.parse(str(e.at));
    const t = Number.isNaN(at) ? this.lastAt || Date.now() : at;
    if (t > this.lastAt) this.lastAt = t;
    if (l.source === "regisseur") this.regisseur(e, t);
    else if (l.source === "mime") this.mime(e as unknown as Message, t, l.id);
    else this.barre(e as BarreLine, t);
    const named = l.source === "mime" ? vmOf(str(e.from)) ?? vmOf(str(e.to)) : str(e.vm);
    const heard = named ? this.nodes.get(named) : undefined;
    if (heard) heard.heardAt = t;
    if (this.replay) this.forgetIdle(t);
    this.changed();
  }

  private lastIdleCheck = 0;
  /** Agents known only from lines that no line has named for IDLE_MS go (and come back if a line names them again). */
  private forgetIdle(now: number) {
    if (now - this.lastIdleCheck < 60_000 && now >= this.lastIdleCheck) return;
    this.lastIdleCheck = now;
    let gone = false;
    for (const n of [...this.nodes.values()]) {
      if (n.inferred && (n.heardAt ?? n.born) < now - IDLE_MS) {
        this.remove(n.vm, true);
        gone = true;
      }
    }
    if (gone) this.changed(true);
  }

  private regisseur(e: Record<string, unknown>, at: number) {
    const ticket = str(e.ticket);
    const vm = str(e.vm);
    const name = str(e.event);
    if (ticket && this.replay) {
      const r = this.rec(ticket);
      r.events.push({ ...e, event: name } as TicketEvent);
      if (r.events.length > MAX_KEPT) r.events.shift();
    }
    let n = vm ? this.nodes.get(vm) : undefined;
    if ((MILESTONE_EVENTS as readonly string[]).includes(name)) {
      const m = milestoneOf({ ...e, event: name } as TicketEvent, isLeadRole(str(e.role) || n?.role || "", this.choices), this.lines);
      if (m && !this.milestones.some((x) => x.key === m.key)) {
        this.milestones.push(m);
        if (this.milestones.length > MAX_KEPT) this.milestones.shift();
      }
    }
    // proposer.notified / proposal.refused name the proposer's vm, whose role they don't say.
    const proposer = name === "proposer.notified" || name === "proposal.refused";
    if (vm && name !== "agent.removed" && name !== "agent.spawned") n = this.ensure(vm, at, proposer ? undefined : str(e.role) || undefined);
    // These two name the proposer's VM beside the proposed ticket, so the ticket isn't that agent's.
    if (n && ticket && name !== "proposer.notified" && name !== "proposal.refused") this.learn(n, ticket);
    switch (name) {
      case "ticket.seen":
        if (ticket && e.state) this.rec(ticket).state = str(e.state);
        break;
      case "agent.spawned":
        if (vm && !n) this.spawn(vm, ticket, str(e.role) || "worker", at);
        else if (n) {
          n.inferred = false;
          if (str(e.role)) n.role = str(e.role);
        }
        break;
      case "agent.removed":
        if (vm) this.remove(vm);
        break;
      case "turn.started":
        if (n) {
          this.to(n, "turn");
          n.question = undefined;
          n.reason = undefined;
        }
        break;
      case "turn.ended":
        if (n) {
          n.turns = typeof e.turn === "number" ? e.turn : n.turns + 1;
          n.tokens += typeof e.tokens === "number" ? e.tokens : 0;
          this.to(n, n.question ? "question" : n.review ? "review" : "waiting");
        }
        break;
      case "wait.started":
        if (n && str(e.type) === "ready-for-review") {
          const id = str(e.message);
          n.review = { id, at: ulidTime(id) ?? at, pull_request: (ticket && this.tickets.get(ticket)?.pull_request) || undefined };
          if (n.state !== "turn") this.to(n, "review");
        }
        break;
      case "wait.ended":
        if (n && str(e.type) === "ready-for-review") {
          n.review = undefined;
          if (n.state === "review") this.to(n, "waiting");
        }
        break;
      case "agent.parked":
        if (n) n.parked = { since: at, reason: str(e.reason) || undefined };
        break;
      case "agent.woken":
        if (n) (n.parked = undefined), (n.wakeFailing = undefined);
        break;
      case "agent.wake-failing":
        if (n) n.wakeFailing = { since: n.wakeFailing?.since ?? at, error: str(e.error) || "unknown error" };
        break;
      case "agent.blocked":
        if (n) {
          this.to(n, "blocked");
          n.reason = str(e.reason) || undefined;
        }
        break;
      case "ticket.state": {
        const r = ticket ? this.rec(ticket) : undefined;
        if (r) {
          r.state = str(e.to);
          r.reason = str(e.why) || undefined;
        }
        const on = [...this.nodes.values()].find((x) => x.ticket === ticket);
        if (on) {
          if (e.to === "blocked") {
            this.to(on, "blocked");
            on.reason = str(e.why) || on.reason;
          } else if (on.state === "blocked") this.to(on, on.question ? "question" : on.review ? "review" : "waiting");
        }
        break;
      }
      case "not-ready":
        if (n && e.kind === "check") {
          n.checkFailedAt = at;
          this.refuse({ at, kind: "check", vm: n.vm, ticket: n.ticket, text: `check failed: ${str(e.reason)}` });
        }
        break;
    }
  }

  private mime(m: Message, at: number, id: string) {
    const from = str(m.from);
    const to = str(m.to);
    const fromVm = vmOf(from);
    const toVm = vmOf(to);
    const vm = fromVm ?? toVm;
    const rec = vm ? this.vmTicket.get(vm) : undefined;
    const msg: Message = { ...m, id: m.id ?? id, at: str(m.at) || undefined } as Message;
    if (this.replay) {
      if (rec) {
        const r = this.rec(rec);
        r.messages.push(msg);
        if (r.messages.length > MAX_KEPT) r.messages.shift();
        if (m.type === "ready-for-review" && !isRefused(m)) {
          const pr = (m.body as { pull_request?: unknown } | undefined)?.pull_request;
          if (typeof pr === "string") r.pull_request = pr;
        }
        if (m.type === "task" && !r.title) {
          const title = (m.body as { title?: unknown } | undefined)?.title;
          if (typeof title === "string") r.title = title;
        }
      }
      for (const h of ["human", "system"] as const) {
        if (from === h || to === h) {
          this.hubMessages[h].push(msg);
          if (this.hubMessages[h].length > MAX_KEPT) this.hubMessages[h].shift();
        }
      }
    }
    if (m.type === "propose-review" && !isRefused(m)) {
      const refs = (m as { refs?: unknown }).refs;
      for (const r of Array.isArray(refs) ? refs : []) {
        if (typeof r === "string" && /\/tickets\/[^/]+\.md$/.test(r)) this.proposedReviews.add(r);
      }
    }
    if (!vm) return;
    this.ensure(vm, at, (fromVm ? from : to).split(":")[0]);
    const hub: Hub = (fromVm ? to : from) === "human" ? "human" : "system";
    const refused = isRefused(m);
    const dir = fromVm ? "out" : "in";
    let refusal: Refusal | undefined;
    if (refused) {
      refusal = { at, kind: "mime", vm, ticket: rec ?? this.nodes.get(vm)?.ticket, dir, text: `${from} → ${to}: ${str(m.type)} refused${m.reason ? `: ${m.reason}` : ""}`, edge: edgeId(vm, hub) };
      this.refuse(refusal);
    }
    this.traffic(vm, hub, at, refusal, dir);
    const n = this.nodes.get(vm);
    if (!n || refused) return;
    if (m.type === "question" && toVm === undefined && to === "human") {
      n.question = { id: msg.id, at: ulidTime(msg.id) ?? at, text: str((m.body as { text?: unknown } | undefined)?.text) };
      if (n.state !== "turn") this.to(n, "question");
    } else if (m.type === "answer" && from === "human" && toVm) {
      n.question = undefined;
      if (n.state === "question") this.to(n, "waiting");
    }
  }

  private barre(b: BarreLine, at: number) {
    const vm = str(b.vm);
    if (!vm) return;
    const list = this.egress.get(vm) ?? [];
    list.push(b);
    if (list.length > MAX_EGRESS) list.shift();
    this.egress.set(vm, list);
    let refusal: Refusal | undefined;
    // The A and AAAA lines of one refused lookup are one refusal.
    if (isBarreRefusal(b) && !this.lookups.repeats(b)) {
      const n = this.nodes.get(vm);
      refusal = { at, kind: "barre", vm, ticket: n?.ticket ?? this.vmTicket.get(vm), dir: "out", text: `barre refused ${barreTarget(b)}${barreReason(b) ? `: ${barreReason(b)}` : ""}`, edge: edgeId(vm, "barre") };
      this.refuse(refusal);
    }
    // Only a refusal travels (and stops on the egress edge); an allowed connection bumps the count.
    this.traffic(vm, "barre", at, refusal, refusal ? "out" : undefined);
  }

  /**
   * The live page's start: the agents regisseur lists now. Adds what the stream hasn't told yet,
   * and takes away what it listed before and no longer does. Never used by a replay.
   */
  syncTickets(list: Ticket[]) {
    this.lastList = list;
    this.work = list.find((t) => t.work)?.work ?? this.work;
    if (this.replay) return;
    const now = Date.now();
    const first = !this.synced;
    this.synced = true;
    const seen = new Set<string>();
    let structural = false;
    // The page's first list places the agents that need the human first (they are what Fit shows first); a place is kept after.
    const need = (a: Agent, t: Ticket) => (waitOf(a)?.kind === "question" ? 0 : waitOf(a) ? 1 : (typeof a.status === "object" && a.status !== null && "blocked" in a.status) || t.state === "blocked" || a.wake_failing ? 2 : 3);
    const agents = list.flatMap((t) => (t.agents ?? []).map((a) => ({ t, a })));
    if (first) agents.sort((x, y) => need(x.a, x.t) - need(y.a, y.t));
    for (const { t, a } of agents) {
      seen.add(a.vm);
      let n = this.nodes.get(a.vm);
      if (!n) {
        n = this.spawn(a.vm, t.ticket, a.role, now);
        if (first) n.appearedAt = undefined; // the page's first list isn't an arrival
        structural = true;
      } else if (n.ticket !== t.ticket) {
        // The list is regisseur's record; a ticket guessed from events yields to it.
        n.ticket = t.ticket;
        n.role = a.role;
        this.vmTicket.set(n.vm, t.ticket);
        this.rec(t.ticket);
        structural = true;
      } else n.role = a.role;
      const blocked = typeof a.status === "object" && a.status !== null && "blocked" in a.status;
      const gone = a.status === "gone";
      const w = waitOf(a);
      const wf = wakeFailingOf(a);
      n.wakeFailing = wf ? { since: wf.since ? Date.parse(wf.since) || undefined : undefined, error: wf.error } : undefined;
      n.parked = a.status === "parked" ? { since: a.parked_since ? Date.parse(a.parked_since) || undefined : undefined, reason: a.parked_reason ?? undefined } : undefined;
      if (w?.kind === "question") {
        if (n.question?.id !== w.message) n.question = { id: w.message, at: ulidTime(w.message), text: "" };
        n.review = undefined;
        this.to(n, "question");
      } else if (w?.kind === "review") {
        n.question = undefined;
        if (n.review?.id !== w.message) n.review = { id: w.message, at: ulidTime(w.message) };
        n.review.pull_request = t.pull_request ?? undefined;
        this.to(n, a.in_turn ? "turn" : "review");
      } else {
        if (n.question) n.question = undefined;
        n.review = undefined;
        this.to(n, gone ? "gone" : blocked || t.state === "blocked" ? "blocked" : a.in_turn ? "turn" : "waiting");
      }
      if (blocked) n.reason = (a.status as { blocked?: { reason?: string } }).blocked?.reason;
      n.turns = a.turns;
      n.tokens = a.tokens;
    }
    for (const n of [...this.nodes.values()]) if (!seen.has(n.vm) && now - n.born > 30_000) this.remove(n.vm), (structural = true);
    this.changed(structural);
  }

  /** The ticket as the API gives it, made from the lines (a replay's panel, and the list's labels). */
  ticket(id: string): Ticket | undefined {
    const r = this.tickets.get(id);
    if (!r) return undefined;
    const agents: Agent[] = [...this.nodes.values()]
      .filter((n) => n.ticket === id)
      .map((n) => ({
        role: n.role,
        vm: n.vm,
        status: n.state === "blocked" ? { blocked: { reason: n.reason } } : n.parked ? "parked" : "active",
        parked_since: n.parked?.since ? new Date(n.parked.since).toISOString() : null,
        parked_reason: n.parked?.reason ?? null,
        wake_failing: n.wakeFailing ? { since: n.wakeFailing.since ? new Date(n.wakeFailing.since).toISOString() : null, error: n.wakeFailing.error } : null,
        turns: n.turns,
        tokens: n.tokens,
        in_turn: n.state === "turn",
        waiting_for_answer: n.question?.id ?? null,
        waiting_for_human: n.question ? { message: n.question.id, type: "question" } : n.review ? { message: n.review.id, type: "ready-for-review" } : null,
      }));
    return { ticket: id, title: r.title, state: r.state, reason: r.reason, pull_request: r.pull_request, agents };
  }
  messages(ticket: string): Message[] {
    return this.tickets.get(ticket)?.messages ?? [];
  }
  events(ticket: string): TicketEvent[] {
    return this.tickets.get(ticket)?.events ?? [];
  }
  egressOf(vm: string): BarreLine[] {
    return this.egress.get(vm) ?? [];
  }
  /** Every VM's lines of barre's, oldest first per VM. */
  egressAll(): BarreLine[] {
    return [...this.egress.values()].flat();
  }
  /** The messages that went to or from `human` or `system`, newest last. */
  hubMessagesOf(h: "human" | "system"): Message[] {
    return this.hubMessages[h];
  }
  title(ticket: string): string | undefined {
    return this.tickets.get(ticket)?.title;
  }

  /** What needs the human, in the order of weight: questions (the longest wait first), blocked tickets, refusals (the newest first). */
  attention(now = this.now()): Attention[] {
    const q: Attention[] = [];
    const rv: Attention[] = [];
    const b: Attention[] = [];
    const wf: Attention[] = [];
    for (const n of this.nodes.values()) {
      if (n.wakeFailing) wf.push({ kind: "wake-failing", target: { node: n.id }, ticket: n.ticket, vm: n.vm, text: n.wakeFailing.error, waited: n.wakeFailing.since === undefined ? undefined : Math.max(0, now - n.wakeFailing.since), at: n.wakeFailing.since });
      if (n.state === "question" && n.question) {
        q.push({ kind: "question", target: { node: n.id }, ticket: n.ticket, vm: n.vm, text: n.question.text, waited: n.question.at === undefined ? undefined : Math.max(0, now - n.question.at), at: n.question.at });
      } else if (n.state === "review" && n.review) {
        const pull_request = n.review.pull_request ?? this.tickets.get(n.ticket)?.pull_request;
        rv.push({ kind: "review", target: { node: n.id }, ticket: n.ticket, vm: n.vm, text: "", waited: n.review.at === undefined ? undefined : Math.max(0, now - n.review.at), at: n.review.at, pull_request, proposed: refsUrl([...this.proposedReviews], taskUrl(this.work, n.ticket)) });
      } else if (n.state === "blocked") {
        b.push({ kind: "blocked", target: { node: n.id }, ticket: n.ticket, vm: n.vm, text: n.reason ?? "blocked" });
      }
    }
    q.sort((x, y) => (y.waited ?? -1) - (x.waited ?? -1) || (x.ticket ?? "").localeCompare(y.ticket ?? ""));
    rv.sort((x, y) => (y.waited ?? -1) - (x.waited ?? -1) || (x.ticket ?? "").localeCompare(y.ticket ?? ""));
    b.sort((x, y) => (x.ticket ?? "").localeCompare(y.ticket ?? ""));
    wf.sort((x, y) => (y.waited ?? -1) - (x.waited ?? -1) || (x.ticket ?? "").localeCompare(y.ticket ?? ""));
    const r: Attention[] = [];
    for (const f of this.refusals) {
      if (!this.marked(f, now)) continue;
      if (!this.nodes.has(f.vm)) continue;
      r.push({ kind: "refused", target: f.edge ? { edge: f.edge } : { node: nodeId(f.vm) }, ticket: f.ticket, vm: f.vm, text: f.text, at: f.at });
    }
    return [...q, ...rv, ...b, ...wf, ...r];
  }

  /** Agents in the order of weight: the same order as the list. */
  ordered(now = this.now()): AgentNode[] {
    const w = (n: AgentNode) => (n.state === "question" ? 0 : n.state === "review" ? 1 : n.state === "blocked" ? 2 : n.wakeFailing ? 2.5 : this.nodeRefusal(n, now) ? 3 : n.state === "turn" ? 4 : n.parked ? 6 : 5);
    return [...this.nodes.values()].sort((a, b) => w(a) - w(b) || a.ticket.localeCompare(b.ticket));
  }
}

export const STATE_WORD: Record<AgentState, { glyph: string; word: string }> = {
  question: { glyph: "?", word: "question waiting" },
  review: { glyph: "?", word: "review" },
  blocked: { glyph: "■", word: "blocked" },
  turn: { glyph: "●", word: "in a turn" },
  waiting: { glyph: "○", word: "waiting" },
  gone: { glyph: "∅", word: "gone" },
};

export type Selection = { node: string; ticket?: string } | { edge: string; vm: string; hub: Hub; ticket?: string };

export interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

/** Where a node is drawn (on its way to its place, when the columns changed). */
export function agentRect(n: AgentNode): Rect {
  return { x: n.rx, y: n.ry, w: NODE_W, h: NODE_H };
}
/** Where a node is going. */
export function placeRect(n: AgentNode): Rect {
  return { x: n.x, y: n.y, w: NODE_W, h: NODE_H };
}
export function hubRect(g: GraphStore, h: Hub): Rect {
  return { ...g.hubShown(h), w: HUB_W, h: HUB_H };
}
export const centre = (r: Rect) => ({ x: r.x + r.w / 2, y: r.y + r.h / 2 });

/** The two ends of an edge, or undefined if its agent is gone. */
export function edgeEnds(g: GraphStore, e: Edge): { a: { x: number; y: number }; b: { x: number; y: number } } | undefined {
  const n = g.nodes.get(e.vm);
  if (!n) return undefined;
  return { a: centre(agentRect(n)), b: centre(hubRect(g, e.hub)) };
}

function segDist(px: number, py: number, a: { x: number; y: number }, b: { x: number; y: number }): number {
  const dx = b.x - a.x;
  const dy = b.y - a.y;
  const len = dx * dx + dy * dy;
  const t = len === 0 ? 0 : Math.max(0, Math.min(1, ((px - a.x) * dx + (py - a.y) * dy) / len));
  return Math.hypot(px - (a.x + t * dx), py - (a.y + t * dy));
}

const inside = (r: Rect, x: number, y: number) => x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h;

/** What is at a point of the world: a node first (the hubs, then the agents), then the nearest edge within `reach` pixels of the frame (at zoom `k`). */
export function hit(g: GraphStore, x: number, y: number, reach = 6, k = 1): Selection | undefined {
  reach /= k;
  for (const h of HUBS) if (inside(hubRect(g, h), x, y)) return { node: h };
  if (k < NAME_ZOOM) {
    // A dot: the nearest one within a thumb's reach (10 pixels of the frame).
    let near: AgentNode | undefined;
    let nearD = 10 / k;
    for (const n of g.nodes.values()) {
      const c = centre(agentRect(n));
      const d = Math.hypot(x - c.x, y - c.y);
      if (d <= nearD) [near, nearD] = [n, d];
    }
    if (near) return { node: near.id, ticket: near.ticket };
  } else for (const n of g.nodes.values()) if (inside(agentRect(n), x, y)) return { node: n.id, ticket: n.ticket };
  let best: Edge | undefined;
  let bestD = reach;
  for (const e of g.edges.values()) {
    const ends = edgeEnds(g, e);
    if (!ends) continue;
    const d = segDist(x, y, ends.a, ends.b);
    if (d <= bestD) {
      best = e;
      bestD = d;
    }
  }
  return best && { edge: best.id, vm: best.vm, hub: best.hub, ticket: g.nodes.get(best.vm)?.ticket };
}

/** The things the keyboard walks through on the canvas: the hubs, then the agents in the list's order. */
export function walk(g: GraphStore): Selection[] {
  return [...HUBS.map((h): Selection => ({ node: h })), ...g.ordered().map((n): Selection => ({ node: n.id, ticket: n.ticket }))];
}

export const same = (a: Selection | undefined, b: Selection | undefined) => !!a && !!b && ("node" in a ? "node" in b && a.node === b.node : "edge" in b && a.edge === b.edge);
