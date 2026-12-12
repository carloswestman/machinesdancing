import { test } from "node:test";
import assert from "node:assert/strict";
import { oneLine } from "./text.ts";
import { NOW_GRID } from "./metrics.ts";

test("a long reason is one line of at most 120 characters ending in …, the quoted value cut first", () => {
  const full = `body doesn't match the schema of progress: at /text: "Studied machinesdancing (read-only) ${"x".repeat(1200)}" is longer than 1000 characters`;
  const short = oneLine(full);
  assert.ok(short.length <= 120, String(short.length));
  assert.match(short, /^body doesn't match the schema of progress: at \/text: "Studied machinesdancing .*…" is longer than 1000 characters$/);
  assert.equal(oneLine("name not allowed"), "name not allowed");
  const plain = oneLine("y".repeat(400));
  assert.equal(plain.length, 120);
  assert.ok(plain.endsWith("…"));
  assert.equal(full.length > 1000, true, "the caller keeps the full text for the title");
});

test("the Now cards are two by two from the smallest width", () => {
  assert.match(NOW_GRID, /(^| )grid-cols-2( |$)/);
  assert.doesNotMatch(NOW_GRID, /(^| )(sm|md):grid-cols/);
});
