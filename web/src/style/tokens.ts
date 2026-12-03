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
