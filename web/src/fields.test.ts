import test from "node:test";
import assert from "node:assert/strict";
import { format, read, shortReason } from "./fields.ts";

const schema = { "x-headline": "title", properties: { ticket: { "x-hide": true }, title: {}, text: {}, n: {} } };

test("the headline first, hidden fields left out, a long string long", () => {
  const text = Array.from({ length: 20 }, (_, i) => `line ${i}`).join("\n");
  const r = read({ ticket: "t", title: "Do it", text, n: 3 }, schema)!;
  assert.deepEqual(r.headline, { kind: "text", text: "Do it" });
  assert.deepEqual(r.rows.map((x) => x.label), ["text", "n"]);
  assert.equal(r.bold, true);
  assert.equal(r.rows[0].value.kind, "long");
  assert.deepEqual(r.rows[1].value, { kind: "text", text: "3" });
});

test("values by what they are", () => {
  assert.deepEqual(format("https://github.com/o/r/pull/12"), { kind: "link", href: "https://github.com/o/r/pull/12", text: "#12" });
  assert.deepEqual(format("https://github.com/o/r/pull/12#pullrequestreview-9"), { kind: "link", href: "https://github.com/o/r/pull/12#pullrequestreview-9", text: "#12" });
  assert.deepEqual(format("https://example.com/x"), { kind: "link", href: "https://example.com/x", text: "https://example.com/x" });
  assert.deepEqual(format("0123456789abcdef0123456789abcdef01234567"), { kind: "mono", text: "0123456" });
  assert.deepEqual(format(["a, b", "c"]), { kind: "list", items: ["a, b", "c"] });
  assert.equal(format("javascript:alert(1)")?.kind, "text");
});

test("no schema, no reading", () => {
  assert.equal(read({ text: "x" }, undefined), undefined);
  assert.equal(read("x", schema), undefined);
});

test("a short headline is bold, a long one is not and folds", () => {
  const s = { "x-headline": "text", properties: { text: {} } };
  assert.equal(read({ text: "short" }, s)!.bold, true);
  const long = "word ".repeat(40);
  assert.equal(read({ text: long }, s)!.bold, false);
  const many = Array.from({ length: 10 }, (_, i) => `l${i}`).join("\n");
  const r = read({ text: many }, s)!;
  assert.equal(r.bold, false);
  assert.equal(r.headline!.kind, "long");
  assert.equal(read({ text: "a\nb" }, s)!.bold, false);
});

test("labels read as words", () => {
  assert.equal(read({ pull_request: "x" }, { properties: { pull_request: {} } })!.rows[0].label, "pull request");
});

test("a refusal shows its reason, not the schema", () => {
  assert.equal(shortReason(`body doesn't match; at /: "x" is required; expected: {"type":"object"}`), `body doesn't match; at /: "x" is required`);
  assert.equal(shortReason("no channel"), "no channel");
});
