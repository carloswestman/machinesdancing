import { createContext, useContext, useId, type ReactNode } from "react";
import { regisseurMark } from "../style/tokens.ts";
import { agentRole, avatarOf, avatarSpec, deliversOf, humanAvatar, type AvatarOf, type AvatarWorld } from "../avatar.ts";

/** What the page knows to place an agent's avatar: the roles' delivery and the tickets' agents (the ticket list's). */
const World = createContext<AvatarWorld>({});
export const AvatarWorldProvider = ({ world, children }: { world: AvatarWorld; children: ReactNode }) => <World.Provider value={world}>{children}</World.Provider>;
export const useAvatarWorld = () => useContext(World);

/** The avatar as inline SVG (nothing fetched), `size` px: a rounded square for an agent, a circle for the human. Its accessible name is the role and the ticket ("lead lead-0101-0429"); there is no legend or help text anywhere: it is learned by seeing it. */
export function AvatarSvg({ who, size, role, className }: { who: AvatarOf; size: number; role?: string; className?: string }) {
  if (who.kind === "human") {
    return (
      <svg width={size} height={size} viewBox="0 0 100 100" role="img" aria-label="you" focusable="false" shapeRendering="crispEdges" className={`shrink-0 ${className ?? ""}`} data-avatar="human">
        <circle cx="50" cy="50" r="50" fill={humanAvatar.tile} />
        <circle cx="50" cy="38" r="15" fill={humanAvatar.glyph} />
        <path d="M22 80a28 24 0 0 1 56 0v2a50 50 0 0 1-56 0z" fill={humanAvatar.glyph} />
      </svg>
    );
  }
  const a = avatarSpec(who.seed, who.delivers);
  return (
    <svg width={size} height={size} viewBox="0 0 7 7" role="img" aria-label={role ? `${role} ${who.seed}` : who.seed} focusable="false" shapeRendering="crispEdges" className={`shrink-0 ${className ?? ""}`} data-avatar="agent" data-kind={who.delivers} data-seed={who.seed}>
      <rect width="7" height="7" rx={7 * 0.22} fill={a.tile} />
      {a.cells.flatMap((row, y) => row.map((on, x) => (on ? <rect key={`${x}-${y}`} x={x} y={y} width="1" height="1" fill={a.pattern} /> : null)))}
    </svg>
  );
}

/** The avatar of whoever sent `from`, or nothing for the system and the room. */
export function Avatar({ from, size, fallback, className }: { from?: string; size: number; fallback?: string; className?: string }) {
  const w = useAvatarWorld();
  const who = avatarOf(from, fallback ? { ...w, fallback } : w);
  return who ? <AvatarSvg who={who} size={size} role={agentRole(from)} className={className} /> : null;
}

/** The avatar of a role's agent on `ticket`, where only those are known (a row of the Messages list). */
export function RoleAvatar({ role, ticket, size }: { role: string; ticket: string; size: number }) {
  const w = useAvatarWorld();
  return <AvatarSvg who={{ kind: "agent", seed: ticket, delivers: deliversOf(role, w.choices) }} size={size} role={role} />;
}

/** The regisseur's (the system's) mark: a fixed 4×4 chessboard in a rounded square, the top-left square light. No legend, no title. */
export function SystemMark({ size, className }: { size: number; className?: string }) {
  const clip = useId();
  return (
    <svg width={size} height={size} viewBox="0 0 12 12" role="img" aria-label="system" focusable="false" shapeRendering="crispEdges" className={`shrink-0 ${className ?? ""}`} data-avatar="system">
      <clipPath id={clip}>
        <rect width="12" height="12" rx={12 * 0.22} />
      </clipPath>
      <rect width="12" height="12" rx={12 * 0.22} fill={regisseurMark.dark} />
      <g clipPath={`url(#${clip})`} fill={regisseurMark.light}>
        {[0, 1, 2, 3].flatMap((y) => [0, 1, 2, 3].filter((x) => (x + y) % 2 === 0).map((x) => <rect key={`${x}-${y}`} x={x * 3} y={y * 3} width="3" height="3" />))}
      </g>
    </svg>
  );
}
