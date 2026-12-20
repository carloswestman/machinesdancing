import test from "node:test";
import assert from "node:assert/strict";
import { format, read } from "./fields.ts";

const schema = { "x-headline": "title", properties: { ticket: { "x-hide": true }, title: {}, text: {}, n: {} } };

test("the headline first, hidden fields left out, a long string long", () => {
  const text = Array.from({ length: 20 }, (_, i) => `line ${i}`).join("\n");
  const r = read({ ticket: "t", title: "Do it", text, n: 3 }, schema)!;
  assert.deepEqual(r.headline, { kind: "text", text: "Do it" });
  assert.deepEqual(r.rows.map((x) => x.label), ["text", "n"]);
  assert.equal(r.rows[0].value.kind, "long");
  assert.deepEqual(r.rows[1].value, { kind: "text", text: "3" });
});

test("values by what they are", () => {
  assert.deepEqual(format("https://github.com/o/r/pull/12"), { kind: "link", href: "https://github.com/o/r/pull/12", text: "#12" });
  assert.deepEqual(format("https://github.com/o/r/pull/12#pullrequestreview-9"), { kind: "link", href: "https://github.com/o/r/pull/12#pullrequestreview-9", text: "#12" });
  assert.deepEqual(format("https://example.com/x"), { kind: "link", href: "https://example.com/x", text: "https://example.com/x" });
  assert.deepEqual(format("0123456789abcdef0123456789abcdef01234567"), { kind: "mono", text: "0123456" });
  assert.deepEqual(format(["a", "b"]), { kind: "text", text: "a, b" });
  assert.equal(format("javascript:alert(1)")?.kind, "text");
});

test("no schema, no reading", () => {
  assert.equal(read({ text: "x" }, undefined), undefined);
  assert.equal(read("x", schema), undefined);
});
