import test from "node:test";
import assert from "node:assert/strict";
import { allowed, entries, violations } from "./licenses.ts";

test("permissive licenses pass, copyleft and unknown fail", () => {
  for (const ok of ["MIT", "ISC", "Apache-2.0", "(MIT OR GPL-3.0)", "(MIT AND BSD-3-Clause)"]) assert.ok(allowed(ok), ok);
  for (const bad of ["MPL-2.0", "GPL-3.0", "LGPL-2.1", "CC-BY-4.0", "UNKNOWN", "SEE LICENSE IN x", "(MIT AND GPL-3.0)"])
    assert.ok(!allowed(bad), bad);
});

test("a lock file with an MPL package is a violation", () => {
  const list = entries({
    packages: {
      "": { version: "1.0.0" },
      "node_modules/a": { version: "1.0.0", license: "MIT" },
      "node_modules/a/node_modules/b": { version: "2.0.0", license: "MPL-2.0", dev: true },
      "node_modules/c": { version: "3.0.0" },
    },
  });
  assert.deepEqual(violations(list).map((e) => e.name), ["b", "c"]);
});

test("a package with no license is a violation", () => {
  assert.equal(violations(entries({ packages: { "node_modules/x": { version: "1" } } })).length, 1);
});
