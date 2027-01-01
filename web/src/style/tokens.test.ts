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

import { DEFAULT_ROLE_COLORS, MIN_HUMAN_DISTANCE, accents, oklab, defaultRoleColor, deltaE, MAX_ROLE_TINT, MIN_ACCENT_DISTANCE, ROLE_COLOR_NAMES, ROLE_TINT, ROLE_TINTS, roleFill, roleColor, roles, text } from "./tokens.ts";

test("every role colour reaches 4.5:1 as text on every surface", () => {
  for (const [name, hex] of Object.entries(roles)) {
    for (const [s, bg] of Object.entries(surfaces)) {
      const c = contrast(hex, bg);
      assert.ok(c >= MIN_TEXT_CONTRAST, `${name} on ${s} is ${c.toFixed(2)}:1`);
    }
  }
});

test("the palette has six distinct colours, none equal to a token", () => {
  assert.equal(ROLE_COLOR_NAMES.length, 6);
  const all = [...Object.values(roles), ...Object.values(colors)];
  assert.equal(new Set(all).size, all.length);
});

test(`every role colour is at least ${MIN_ACCENT_DISTANCE} ΔE(OKLab) from every status accent`, () => {
  for (const [name, hex] of Object.entries(roles)) {
    for (const [a, acc] of Object.entries(accents)) {
      const d = deltaE(hex, acc);
      assert.ok(d >= MIN_ACCENT_DISTANCE, `${name} is ${d.toFixed(3)} from ${a}`);
    }
  }
});

test("the role colours are quiet: low chroma", () => {
  for (const [name, hex] of Object.entries(roles)) {
    const [, a, b] = oklab(hex);
    assert.ok(Math.hypot(a, b) < 0.07, `${name} chroma ${Math.hypot(a, b).toFixed(3)}`);
  }
});

test("text keeps 4.5:1 on every role's bubble fill, at every strength the app supports", () => {
  for (const tint of ROLE_TINTS) {
    for (const [name, hex] of Object.entries(roles)) {
      const fill = roleFill(hex, tint);
      for (const t of ["fg", "body", "muted"] as const) {
        const c = contrast(text[t], fill);
        assert.ok(c >= MIN_TEXT_CONTRAST, `${t} on ${name} at ${tint} is ${c.toFixed(2)}:1`);
      }
      // and the author's name, in the role's own colour, on its own fill
      assert.ok(contrast(hex, fill) >= MIN_TEXT_CONTRAST, `${name} on its own fill at ${tint}: ${contrast(hex, fill).toFixed(2)}`);
    }
  }
  assert.equal(MAX_ROLE_TINT, Math.max(...ROLE_TINTS));
  assert.ok(ROLE_TINTS.includes(ROLE_TINT as never) && ROLE_TINT === 0.25);
});

test("a fill is clearly apart from the panel, more so with the strength", () => {
  for (const hex of Object.values(roles)) {
    const d = ROLE_TINTS.map((t) => deltaE(roleFill(hex, t), surfaces.panel));
    assert.ok(d[0] < d[1] && d[1] < d[2] && d[0] > 0.03, d.join());
  }
});

test("a role's colour is stable from its name, and an instance's pick wins", () => {
  assert.equal(defaultRoleColor("worker"), defaultRoleColor("worker"));
  assert.equal(roleColor("worker"), roles[defaultRoleColor("worker")]);
  assert.equal(roleColor("worker", "clay"), roles.clay);
  assert.equal(roleColor("worker", "nonsense"), roles[defaultRoleColor("worker")]);
  const used = new Set(["worker", "lead", "reviewer", "scribe", "planner", "tester", "ops", "docs"].map(defaultRoleColor));
  assert.ok(used.size >= 3, "the hash spreads over the palette");
});

test(`every role colour is at least ${MIN_HUMAN_DISTANCE} from the amber of "needs you"`, () => {
  for (const [name, hex] of Object.entries(roles)) assert.ok(deltaE(hex, accents.human) >= MIN_HUMAN_DISTANCE, `${name}: ${deltaE(hex, accents.human).toFixed(3)}`);
});

test("the common role names get three clearly different, non-warm colours by default", () => {
  const got = ["worker", "lead", "worker-local"].map(defaultRoleColor);
  assert.equal(new Set(got).size, 3, got.join());
  for (const g of got) assert.ok((DEFAULT_ROLE_COLORS as readonly string[]).includes(g) && g !== "rose" && g !== "clay", g);
  for (const a of got) for (const b of got) if (a !== b) assert.ok(deltaE(roles[a], roles[b]) >= 0.05, `${a} vs ${b}`);
});
