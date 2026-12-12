// Small text helpers. Pure: no DOM.

/** The first `n` lines of a text that aren't blank. */
export function firstLines(text: string | undefined, n = 2): string {
  return (text ?? "")
    .split("\n")
    .filter((l) => l.trim())
    .slice(0, n)
    .join("\n");
}

/** One line for a long reason: at most `max` characters, ending in "…". A quoted value (`at /text: "…" is longer…`) is cut first, so the rest stays whole. */
export function oneLine(reason: string, max = 120): string {
  const text = reason.replace(/\s+/g, " ").trim();
  if (text.length <= max) return text;
  const open = text.indexOf('"');
  const close = text.lastIndexOf('"');
  if (open >= 0 && close > open) {
    const keep = max - (text.length - (close - open - 1)) - 1;
    if (keep >= 8) return `${text.slice(0, open + 1)}${text.slice(open + 1, open + 1 + keep).trimEnd()}…${text.slice(close)}`;
  }
  return `${text.slice(0, max - 1).trimEnd()}…`;
}
