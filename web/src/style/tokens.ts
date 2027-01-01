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
 * Avatars: a generated pixel pattern per agent, seeded from its ticket id (avatar.ts). Workers and every role that
 * delivers pull requests have a neutral tile and one of these inks, a muted band that avoids the status hues.
 */
export const avatarInks = ["#cf8cb8", "#8894d0", "#63b5b4", "#e39e86", "#c5abd9", "#72bca8", "#cb87a1", "#7195c3"] as const;
/** The tile behind a worker's pattern. */
export const workerTile = "#1c2024";
/** Leads, and every role that delivers messages: a coloured tile and a light pattern, two colours. */
export const leadTiles = [
  { tile: "#2f5f5a", pattern: "#d7f0ec" },
  { tile: "#3c4f7a", pattern: "#dde6fa" },
  { tile: "#5a4a72", pattern: "#ece3f7" },
] as const;
/** The human's avatar: a circle with a person glyph. */
export const humanAvatar = { glyph: "#9aa9bd", tile: "#25364d" } as const;
/** The regisseur's mark: a muted chessboard, always the same. The tile's own fill is the dark square. */
export const regisseurMark = { light: "#465163", dark: "#2c3443" } as const;
/** The human's bubble, on the right: the only tinted bubble. */
export const humanBubble = { fill: "#1e2f44", border: "#2f4868" } as const;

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

/** A colour in OKLab (Björn Ottosson's matrices), for distances that follow what the eye sees. */
export function oklab(hex: string): [number, number, number] {
  const n = parseInt(hex.slice(1), 16);
  const r = channel((n >> 16) & 255), g = channel((n >> 8) & 255), b = channel(n & 255);
  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
  const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
  const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
  return [0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s, 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s, 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s];
}

/** The distance of two colours in OKLab (ΔE_OK, the Euclidean distance; ×100 it is the "ΔE 15" of the avatar rule). */
export function deltaE(a: string, b: string): number {
  const [x, y] = [oklab(a), oklab(b)];
  return Math.hypot(x[0] - y[0], x[1] - y[1], x[2] - y[2]);
}

/**
 * Each avatar ink stays at least this far (ΔE_OK; 0.065 is ΔE 6.5 on the ×100 scale) from every status accent. No bright ink
 * can be ΔE 15 from all five accents (they cover the hue circle); the eight inks reach 6.9. What keeps an avatar apart from a
 * status is its form: a small pattern on a tile, against borders, glows and marks.
 */
export const MIN_INK_DISTANCE = 0.065;
/** An avatar's pattern on its tile: at least 3:1, as a graphic (not text). */
export const MIN_AVATAR_CONTRAST = 3;
/** A worker's ink on its tile: at least 4.5:1 (the inks reach 5.3). */
export const MIN_INK_CONTRAST = 4.5;
