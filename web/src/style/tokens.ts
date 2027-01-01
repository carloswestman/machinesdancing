// The style guide's start: colour tokens, type scale. One source: Tailwind
// reads it (tailwind.config.ts) and the tests check it (tokens.test.ts).
// Dark, readable first: every text colour keeps at least 4.5:1 against every
// surface it is set on. Each accent has one meaning, and no meaning is
// carried by colour alone: the UI pairs it with a glyph and a word.

export const surfaces = {
  void: "#070a10", // the page
  panel: "#0e1520", // panels
  raised: "#152031", // rows, hover, inputs
} as const;

export const text = {
  fg: "#e8eef6", // headings, bold, UI text
  body: "#cdd7e4", // running text of rendered Markdown: a softened fg, for reading
  muted: "#9aa9bd", // secondary
} as const;

export const accents = {
  human: "#ffc247", // needs the human: a question waiting
  blocked: "#c9a0ff", // blocked
  refused: "#ff7088", // a refusal, a failed check
  active: "#4cc9f0", // an agent working
  allowed: "#5ee38f", // allowed, done
} as const;

/**
 * The second family: a quiet colour per role, for marks (a name, a thin edge, an outline, a very faint tint), never a
 * loud fill. Muted on purpose: low chroma (OKLab chroma under 0.07) and mid-to-high lightness, so each reads as text on
 * the dark surfaces yet can't be taken for a status accent, which are the only saturated colours. Named, so an
 * instance can pick one with `color = "<name>"` on a role (regisseur's `PALETTE` must list the same names; a regisseur
 * test reads this file to check).
 */
export const roles = {
  slate: "#8fa6c7", // dusty slate blue
  sage: "#9bb59a", // sage
  mist: "#7eaeb0", // muted teal-grey
  rose: "#bf9c9f", // rose-taupe
  lilac: "#a9a3bd", // lilac-grey
  clay: "#c09a84", // clay
} as const;

/** The names a role gets by default: the cool ones. The warm ones (rose, clay) sit near the amber of "needs you", so they are an instance's pick and never a default. */
export const DEFAULT_ROLE_COLORS = ["slate", "sage", "mist", "lilac"] as const;

export type RoleColorName = keyof typeof roles;
export const ROLE_COLOR_NAMES = Object.keys(roles) as RoleColorName[];

/** How strongly an agent's bubble is filled with its role's colour: one constant, the strength of the fill over the panel. */
export const ROLE_TINT = 0.25;
/** The strengths the app supports, for the human to choose from; the tests hold text readable at every one. */
export const ROLE_TINTS = [0.15, 0.25, 0.35] as const;
/** The strongest of them. */
export const MAX_ROLE_TINT = 0.35;
/** How much of the role colour is kept when it is darkened to make a fill (the rest is black): light text needs a dark ground. */
export const ROLE_FILL_DEPTH = 0.7;

/** A role's bubble fill as #rrggbb: its colour darkened, laid over the panel at `tint`. */
export function roleFill(hex: string, tint: number = ROLE_TINT): string {
  return mix(mix(hex, "#000000", ROLE_FILL_DEPTH), surfaces.panel, tint);
}

/** A role's palette name by default: a stable hash (FNV-1a, from its higher bits: the low ones are weak) of its name into the cool names (`DEFAULT_ROLE_COLORS`). */
export function defaultRoleColor(role: string): RoleColorName {
  let h = 0x811c9dc5;
  for (let i = 0; i < role.length; i++) h = Math.imul(h ^ role.charCodeAt(i), 0x01000193) >>> 0;
  return DEFAULT_ROLE_COLORS[(h >>> 8) % DEFAULT_ROLE_COLORS.length];
}

/** The hex of a role's colour: its instance's pick if that is in the palette, else the default from its name. */
export function roleColor(role: string, picked?: string | null): string {
  return roles[picked && picked in roles ? (picked as RoleColorName) : defaultRoleColor(role)];
}

/** `hex` laid over `under` at `alpha`, as #rrggbb. */
export function mix(hex: string, under: string, alpha: number): string {
  const a = parseInt(hex.slice(1), 16);
  const b = parseInt(under.slice(1), 16);
  const c = (sh: number) => Math.round(((a >> sh) & 255) * alpha + ((b >> sh) & 255) * (1 - alpha));
  return `#${((c(16) << 16) | (c(8) << 8) | c(0)).toString(16).padStart(6, "0")}`;
}

/** `hex` as a CSS colour with an alpha, for a fill that lies over whatever is under it. */
export function withAlpha(hex: string, alpha: number): string {
  const n = parseInt(hex.slice(1), 16);
  return `rgba(${(n >> 16) & 255}, ${(n >> 8) & 255}, ${n & 255}, ${alpha})`;
}

/** A colour in OKLab (Björn Ottosson's matrices), for distances that follow what the eye sees. */
export function oklab(hex: string): [number, number, number] {
  const n = parseInt(hex.slice(1), 16);
  const lin = (v: number) => channel(v);
  const r = lin((n >> 16) & 255), g = lin((n >> 8) & 255), b = lin(n & 255);
  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
  const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
  const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
  return [0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s, 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s, 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s];
}

/** The distance of two colours in OKLab (ΔE_OK: the Euclidean distance; 0.02 is about a just-noticeable difference). */
export function deltaE(a: string, b: string): number {
  const [x, y] = [oklab(a), oklab(b)];
  return Math.hypot(x[0] - y[0], x[1] - y[1], x[2] - y[2]);
}

/** Each role colour stays at least this far (ΔE_OK) from every status accent, and from the other role colours' accents alike: well past "just noticeable" (0.02), so a role mark is never read as a status. */
export const MIN_ACCENT_DISTANCE = 0.1;
/** From amber (`human`, "needs you") a role colour must be clearly farther: next to its glow the warm ones read as the same family. */
export const MIN_HUMAN_DISTANCE = 0.16;

export const lines = {
  line: "#2b3a50", // borders: not text, 3:1 against the panel is enough
} as const;

/** Chart series. Each has at least 4.5:1 against every surface (tested), so a mark
 * can be read on the panel; none is the only signal either: a chart names its
 * series in a legend and has its numbers as a table. Where a series is the same
 * thing as an accent it has the accent's colour: agent time is active, waiting for
 * the human is human, refusals are refused, done is allowed, blocked is blocked. */
export const chart = {
  agent: accents.active, // agent time, throughput's cousin: work done
  human: accents.human, // waiting for the human
  other: "#9aa9bd", // queue and the rest of the cycle: no meaning, so muted
  done: accents.allowed, // tickets done
  blocked: accents.blocked, // blocked reasons
  refused: accents.refused, // refusals
  check: "#ff9f6b", // failed ready-for-review: the check
  nudge: "#f2d36b", // failed ready-for-review: the nudge
  tokensIn: "#6ea8fe", // input tokens
  tokensOut: "#f49ad2", // output tokens
  cacheWrite: "#7ee0cf", // cache written
  cacheRead: "#b9c4d6", // cache read
  turns: "#8fd1ff", // turns
  budget: "#e8eef6", // a budget's limit: a dashed line in the text colour
  grid: "#2b3a50", // gridlines (not text)
} as const;

export const colors = { ...surfaces, ...text, ...accents, ...lines };


export const fontFamily = {
  // System fonts only: nothing is fetched, the CSP has no exceptions.
  sans: ['system-ui', '-apple-system', '"Segoe UI"', "Roboto", '"Helvetica Neue"', "Arial", "sans-serif"],
  mono: ["ui-monospace", '"SF Mono"', "Menlo", "Consolas", '"Liberation Mono"', "monospace"],
};

// A modular scale, ratio 1.2, from 0.75rem.
export const fontSize: Record<string, [string, { lineHeight: string }]> = {
  xs: ["0.75rem", { lineHeight: "1.1rem" }],
  sm: ["0.875rem", { lineHeight: "1.3rem" }],
  base: ["1rem", { lineHeight: "1.5rem" }],
  lg: ["1.2rem", { lineHeight: "1.7rem" }],
  xl: ["1.44rem", { lineHeight: "2rem" }],
  "2xl": ["1.73rem", { lineHeight: "2.2rem" }],
};

/** Pairs of (text, surface) that must reach the minimum contrast. */
export const textPairs: [keyof typeof text | keyof typeof accents, keyof typeof surfaces][] = [];
for (const fg of [...Object.keys(text), ...Object.keys(accents)] as (keyof typeof text | keyof typeof accents)[]) {
  for (const bg of Object.keys(surfaces) as (keyof typeof surfaces)[]) textPairs.push([fg, bg]);
}

export const MIN_TEXT_CONTRAST = 4.5;
export const MIN_BORDER_CONTRAST = 1.5;

function channel(v: number): number {
  const s = v / 255;
  return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
}

export function luminance(hex: string): number {
  const n = parseInt(hex.slice(1), 16);
  return 0.2126 * channel((n >> 16) & 255) + 0.7152 * channel((n >> 8) & 255) + 0.0722 * channel(n & 255);
}

/** WCAG contrast ratio of two #rrggbb colours. */
export function contrast(a: string, b: string): number {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}
