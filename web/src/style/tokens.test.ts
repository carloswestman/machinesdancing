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

import { MIN_INK_CONTRAST, avatarInks, humanAvatar, humanBubble, leadTiles, MIN_AVATAR_CONTRAST, MIN_INK_DISTANCE, workerTile, deltaE, accents as acc, text } from "./tokens.ts";

test("every avatar ink keeps 4.5:1 on the worker tile; the lead patterns keep 3:1 on theirs", () => {
  for (const ink of avatarInks) assert.ok(contrast(ink, workerTile) >= MIN_INK_CONTRAST, `${ink}: ${contrast(ink, workerTile).toFixed(2)}`);
  for (const t of leadTiles) assert.ok(contrast(t.pattern, t.tile) >= MIN_AVATAR_CONTRAST, `${t.pattern} on ${t.tile}`);
  assert.ok(contrast(humanAvatar.glyph, humanAvatar.tile) >= MIN_AVATAR_CONTRAST);
});

test(`every avatar ink is at least ΔE ${MIN_INK_DISTANCE * 100} (OKLab×100) from every status accent (the palette reaches 6.9)`, () => {
  for (const ink of avatarInks) {
    for (const [name, a] of Object.entries(acc)) assert.ok(deltaE(ink, a) >= MIN_INK_DISTANCE, `${ink} is ${(deltaE(ink, a) * 100).toFixed(1)} from ${name}`);
  }
});

test("text keeps 4.5:1 on the human's tinted bubble", () => {
  for (const t of Object.values(text)) assert.ok(contrast(t, humanBubble.fill) >= MIN_TEXT_CONTRAST);
});
