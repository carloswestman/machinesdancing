// Small text helpers. Pure: no DOM.

/** The first `n` lines of a text that aren't blank. */
export function firstLines(text: string | undefined, n = 2): string {
  return (text ?? "")
    .split("\n")
    .filter((l) => l.trim())
    .slice(0, n)
    .join("\n");
}
