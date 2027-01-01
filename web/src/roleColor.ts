// A role's quiet colour (docs/design/web-app.md, the style section): the instance's pick, else a stable
// default from the role's name. Human and system are neutral and have none.

import { roleColor, ROLE_TINT, withAlpha } from "./style/tokens.ts";

/** What the page knows of the roles' picks: `choices.roles`. */
export type RoleColors = { roles: { role: string; color?: string | null }[] } | undefined;

/** The role an endpoint name is: `worker:abcd1234` is `worker`; the human, system, barre, rooms and bare VMs have none. */
export function roleOf(endpoint?: string): string | undefined {
  if (!endpoint || endpoint === "human" || endpoint === "system" || endpoint === "barre" || endpoint.startsWith("room:")) return undefined;
  const role = endpoint.includes(":") ? endpoint.slice(0, endpoint.indexOf(":")) : endpoint;
  return /^[0-9a-f]{8}$/.test(role) ? undefined : role;
}

/** A role's colour as #rrggbb: its instance's pick if it has one, else from its name. */
export function roleHex(role: string, c?: RoleColors): string {
  return roleColor(role, c?.roles.find((r) => r.role === role)?.color);
}

/** What a bubble from `from` wears: its colour, and the fill tint; none for the human and the system. */
export function markOf(from: string | undefined, c?: RoleColors, tint: number = ROLE_TINT): { color: string; fill: string } | undefined {
  const role = roleOf(from);
  if (!role) return undefined;
  const color = roleHex(role, c);
  return { color, fill: withAlpha(color, tint) };
}
