// Avatars (docs/design/web-app.md, the style section): a generated pixel pattern, GitHub-identicon style: a 5×5 grid mirrored
// left to right (15 bits: columns 0 to 2, column 2 the middle) in a 7×7 cell grid with a one-cell margin. It is seeded from the
// TICKET id, never the VM id, so an agent keeps its avatar across restarts and parking. Agents are rounded squares; the
// human is a circle with a person glyph; the system has none. What a role delivers decides the look, never its name.
// Pure: no DOM.

import { avatarInks, humanAvatar, leadTiles, workerTile } from "./style/tokens.ts";

/** What a role delivers, as its avatar cares: messages (a lead's kind) or pull requests (a worker's). */
export type AvatarKind = "pull-request" | "messages";

/** FNV-1a, 32 bits: stable, and the same everywhere. */
export function hash(s: string): number {
  let h = 0x811c9dc5;
  for (let i = 0; i < s.length; i++) h = Math.imul(h ^ s.charCodeAt(i), 0x01000193) >>> 0;
  return h;
}

export interface AvatarSpec {
  /** The 7×7 cells, row by row; true is a pattern cell. The margin is never set. */
  cells: boolean[][];
  tile: string;
  pattern: string;
}

/** The avatar of an agent on ticket `seed`, for a role that delivers `kind`. */
export function avatarSpec(seed: string, kind: AvatarKind): AvatarSpec {
  const h = hash(seed);
  // The bits of the 15: a second, well-mixed round, so that nearby ids don't share patterns.
  let bits = hash(`${seed}\u0000pattern`) & 0x7fff;
  if (bits === 0) bits = 0x0421; // never blank
  const cells = Array.from({ length: 7 }, () => Array<boolean>(7).fill(false));
  for (let row = 0; row < 5; row++) {
    for (let col = 0; col < 3; col++) {
      if (!((bits >> (row * 3 + col)) & 1)) continue;
      cells[row + 1][col + 1] = true;
      cells[row + 1][5 - col] = true; // mirrored: column 2 is the middle
    }
  }
  if (kind === "messages") {
    const t = leadTiles[(h >>> 8) % leadTiles.length];
    return { cells, tile: t.tile, pattern: t.pattern };
  }
  return { cells, tile: workerTile, pattern: avatarInks[(h >>> 8) % avatarInks.length] };
}

export { humanAvatar };

/** A message's author as an avatar wants it: an agent (its ticket, what its role delivers), the human, or nobody (the system, the room). */
export type AvatarOf = { kind: "agent"; seed: string; delivers: AvatarKind } | { kind: "human" };

/** What is known to place an agent: its role's delivery, and which ticket its VM is on. */
export interface AvatarWorld {
  /** `choices.roles`: which roles deliver messages. */
  choices?: { roles: { role: string; delivers?: string }[] };
  /** The agents the ticket list names: `role`, `vm`, and the ticket they are on. */
  tickets?: { ticket: string; agents?: { vm: string; role: string }[] }[];
  /** The ticket to seed from when the VM isn't on a ticket any more. */
  fallback?: string;
}

/** The role part and the VM part of an endpoint `role:vm`; none for the human, the system, rooms, and a bare VM. */
function agentOf(endpoint?: string): { role: string; vm?: string } | undefined {
  if (!endpoint || endpoint === "human" || endpoint === "system" || endpoint === "barre" || endpoint.startsWith("room:")) return undefined;
  const i = endpoint.indexOf(":");
  const role = i < 0 ? endpoint : endpoint.slice(0, i);
  if (/^[0-9a-f]{8}$/.test(role)) return undefined;
  return { role, vm: i < 0 ? undefined : endpoint.slice(i + 1) };
}

/** Whether a role delivers messages (a lead's kind): by what it delivers, and until the roles are known, by the conventional name `lead`. */
export function deliversOf(role: string, choices?: AvatarWorld["choices"]): AvatarKind {
  const known = choices?.roles.find((r) => r.role === role);
  return (known ? known.delivers === "messages" : role === "lead") ? "messages" : "pull-request";
}

/** The role of an agent endpoint, for an avatar's accessible name. */
export const agentRole = (endpoint?: string): string | undefined => agentOf(endpoint)?.role;

export function avatarOf(from: string | undefined, w: AvatarWorld = {}): AvatarOf | undefined {
  if (from === "human") return { kind: "human" };
  const a = agentOf(from);
  if (!a) return undefined;
  const ticket = a.vm ? w.tickets?.find((t) => t.agents?.some((x) => x.vm === a.vm))?.ticket : undefined;
  // A VM that isn't on a ticket any more: the conversation's ticket, else the role (never the VM).
  return { kind: "agent", seed: ticket ?? w.fallback ?? a.role, delivers: deliversOf(a.role, w.choices) };
}
