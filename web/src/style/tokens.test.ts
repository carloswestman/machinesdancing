import test from "node:test";
import assert from "node:assert/strict";
import { colors, contrast, lines, MIN_BORDER_CONTRAST, MIN_TEXT_CONTRAST, surfaces, textPairs } from "./tokens.ts";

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
