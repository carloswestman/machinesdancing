// The spike's graph model, shared by both drawings so the data is the same: agents come and go
// with regisseur's events, and every mime line (and barre refusal) is a particle on an edge.

import type { ReplayLine } from "../src/replay.ts";

export type Hub = "human" | "system" | "barre";
export type AgentState = "idle" | "turn" | "question" | "review" | "blocked";

export interface Agent {
  vm: string;
  ticket: string;
  slot: number;
  x: number;
  y: number;
  state: AgentState;
}

export interface Particle {
  id: number;
  agent: string;
  hub: Hub;
  /** True when it travels from the hub to the agent. */
  inbound: boolean;
  t0: number;
  dur: number;
  refused: boolean;
}

export const WIDTH = 1200;
export const HEIGHT = 760;
export const HUBS: Record<Hub, { x: number; y: number; label: string }> = {
  human: { x: 40, y: 380, label: "human" },
  system: { x: 1130, y: 380, label: "system" },
  barre: { x: 600, y: 24, label: "barre" },
};
export const PARTICLE_MS = 900;
const COLS = 10;

export function slotPosition(slot: number): { x: number; y: number } {
  return { x: 170 + (slot % COLS) * 95, y: 110 + Math.floor(slot / COLS) * 85 };
}

export const edgeId = (vm: string, hub: Hub) => `${vm}|${hub}`;

export class Store {
  agents = new Map<string, Agent>();
  particles: Particle[] = [];
  /** Bumps when the set of agents changes. */
  structure = 0;
  lines = 0;
  maxParticles = 0;
  private next = 1;
  private slots = new Set<number>();
  private structureListeners = new Set<() => void>();
  private edgeListeners = new Map<string, Set<() => void>>();
  private nodeListeners = new Map<string, Set<() => void>>();
  /** Per edge: the particles on it now (a new array when it changes). */
  private byEdge = new Map<string, Particle[]>();

  onStructure = (f: () => void) => {
    this.structureListeners.add(f);
    return () => this.structureListeners.delete(f);
  };
  private sub(map: Map<string, Set<() => void>>, k: string, f: () => void) {
    let s = map.get(k);
    if (!s) map.set(k, (s = new Set()));
    s.add(f);
    return () => s.delete(f);
  }
  onEdge = (k: string, f: () => void) => this.sub(this.edgeListeners, k, f);
  onNode = (k: string, f: () => void) => this.sub(this.nodeListeners, k, f);
  edge(k: string): Particle[] {
    return this.byEdge.get(k) ?? EMPTY;
  }

  private fire(map: Map<string, Set<() => void>>, k: string) {
    map.get(k)?.forEach((f) => f());
  }
  private setState(a: Agent, s: AgentState) {
    if (a.state === s) return;
    a.state = s;
    this.fire(this.nodeListeners, a.vm);
  }
  private spawn(vm: string, ticket: string) {
    let slot = 0;
    while (this.slots.has(slot)) slot++;
    this.slots.add(slot);
    this.agents.set(vm, { vm, ticket, slot, ...slotPosition(slot), state: "idle" });
    this.structure++;
    this.structureListeners.forEach((f) => f());
  }
  private remove(vm: string) {
    const a = this.agents.get(vm);
    if (!a) return;
    this.slots.delete(a.slot);
    this.agents.delete(vm);
    this.structure++;
    this.structureListeners.forEach((f) => f());
  }
  private particle(agent: string, hub: Hub, inbound: boolean, refused: boolean, now: number) {
    if (!this.agents.has(agent)) return;
    const p: Particle = { id: this.next++, agent, hub, inbound, t0: now, dur: PARTICLE_MS, refused };
    this.particles.push(p);
    const k = edgeId(agent, hub);
    this.byEdge.set(k, [...this.edge(k), p]);
    this.fire(this.edgeListeners, k);
    this.maxParticles = Math.max(this.maxParticles, this.particles.length);
  }

  /** One line of the replay. `quiet` is for warming the state up: no particles. */
  apply(l: ReplayLine, now: number, quiet = false) {
    this.lines++;
    const e = l.event;
    if (l.source === "regisseur") {
      const vm = String(e.vm ?? "");
      switch (e.event) {
        case "agent.spawned":
          if (!this.agents.has(vm)) this.spawn(vm, String(e.ticket));
          break;
        case "agent.removed":
          this.remove(vm);
          break;
        case "turn.started":
          this.agents.has(vm) && this.setState(this.agents.get(vm)!, "turn");
          break;
        case "turn.ended":
          this.agents.has(vm) && this.setState(this.agents.get(vm)!, e.asked ? "question" : "idle");
          break;
        case "agent.blocked":
          this.agents.has(vm) && this.setState(this.agents.get(vm)!, "blocked");
          break;
        case "ticket.state": {
          const a = [...this.agents.values()].find((x) => x.ticket === e.ticket);
          if (a) this.setState(a, e.to === "review" ? "review" : e.to === "blocked" ? "blocked" : "idle");
          break;
        }
      }
      return;
    }
    if (quiet) return;
    if (l.source === "barre") {
      this.particle(String(e.vm), "barre", false, true, now);
      return;
    }
    const from = String(e.from);
    const to = String(e.to);
    const refused = e.outcome === "refused";
    const vm = (s: string) => (s.startsWith("worker:") ? s.slice(7) : undefined);
    const fromVm = vm(from);
    const toVm = vm(to);
    if (fromVm) {
      const hub: Hub = to === "human" ? "human" : "system";
      this.particle(fromVm, hub, false, refused, now);
    } else if (toVm) {
      this.particle(toVm, from === "human" ? "human" : "system", true, refused, now);
    }
  }

  /** Drops the particles whose time is up. */
  prune(now: number) {
    if (this.particles.length === 0) return;
    const gone = this.particles.filter((p) => now - p.t0 >= p.dur);
    if (gone.length === 0) return;
    this.particles = this.particles.filter((p) => now - p.t0 < p.dur);
    const keys = new Set(gone.map((p) => edgeId(p.agent, p.hub)));
    for (const k of keys) {
      const rest = this.edge(k).filter((p) => now - p.t0 < p.dur);
      if (rest.length) this.byEdge.set(k, rest);
      else this.byEdge.delete(k);
      this.fire(this.edgeListeners, k);
    }
  }
}

const EMPTY: Particle[] = [];

export const COLORS: Record<AgentState, string> = { idle: "#6b7280", turn: "#2563eb", question: "#d97706", review: "#7c3aed", blocked: "#dc2626" };
