import test from "node:test";
import assert from "node:assert/strict";
import { chart, colors, contrast, lines, MIN_BORDER_CONTRAST, MIN_TEXT_CONTRAST, surfaces, textPairs } from "./tokens.ts";

test("contrast of white on black is 21", () => {
  assert.ok(Math.abs(contrast("#ffffff", "#000000") - 21) < 0.01);
});

test("every text colour reaches 4.5:1 on every surface", () => {
  for (const [fg, bg] of textPairs) {
    const c = contrast(colors[fg], colors[bg]);
    assert.ok(c >= MIN_TEXT_CONTRAST, `${fg} on ${bg} is ${c.toFixed(2)}:1`);
  }
});

test("borders can be told from the panel", () => {
  assert.ok(contrast(lines.line, surfaces.panel) >= MIN_BORDER_CONTRAST);
});

test("the accents are all different", () => {
  assert.equal(new Set(Object.values(colors)).size, Object.values(colors).length);
});

test("every chart series reaches 4.5:1 on every surface, apart from the gridlines", () => {
  for (const [name, hex] of Object.entries(chart)) {
    if (name === "grid") continue;
    for (const [s, bg] of Object.entries(surfaces)) {
      const c = contrast(hex, bg);
      assert.ok(c >= MIN_TEXT_CONTRAST, `${name} on ${s} is ${c.toFixed(2)}:1`);
    }
  }
});

test("series that sit side by side in one chart are different colours", () => {
  const groups = [
    ["agent", "human", "other"],
    ["check", "nudge"],
    ["tokensIn", "tokensOut", "cacheWrite", "cacheRead"],
    ["turns", "tokensIn", "budget"],
  ] as const;
  for (const g of groups) assert.equal(new Set(g.map((k) => chart[k])).size, g.length, g.join(", "));
});
