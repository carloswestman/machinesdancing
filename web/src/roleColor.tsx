// The components' side of a role's colour: the instance's picks reach them through a context, filled
// from the ticket list's `choices` (the pure rules are in roleColor.ts).

import { createContext, useContext, type ReactNode } from "react";
import { roleHex, type RoleColors } from "./roleColor.ts";
import { ROLE_TINT } from "./style/tokens.ts";

const Ctx = createContext<{ choices: RoleColors; tint: number }>({ choices: undefined, tint: ROLE_TINT });
/** `tint` is for the comparison of strengths (and tests); the app leaves it, and has the one constant. */
export const RoleColorsProvider = ({ choices, tint = ROLE_TINT, children }: { choices: RoleColors; tint?: number; children: ReactNode }) => <Ctx.Provider value={{ choices, tint }}>{children}</Ctx.Provider>;
export const useRoleColors = () => useContext(Ctx).choices;
export const useRoleTint = () => useContext(Ctx).tint;

/** A role's name in its colour: the word stays, the colour only marks it. */
export function RoleName({ role, className, children }: { role: string; className?: string; children?: ReactNode }) {
  const c = useRoleColors();
  return (
    <span className={className} style={{ color: roleHex(role, c) }}>
      {children ?? role}
    </span>
  );
}
