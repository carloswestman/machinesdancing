import test from "node:test";
import assert from "node:assert/strict";
import { markOf, roleHex, roleOf } from "./roleColor.ts";
import { roleFill, ROLE_TINT, roles } from "./style/tokens.ts";

test("roleOf: a role from an endpoint; the human, the system, rooms and bare VMs have none", () => {
  assert.equal(roleOf("worker:abcd1234"), "worker");
  assert.equal(roleOf("lead"), "lead");
  for (const e of ["human", "system", "barre", "room:ticket:x", "abcd1234", undefined]) assert.equal(roleOf(e), undefined, String(e));
});

test("markOf: neutral for the human and the system; a role's colour and fill otherwise", () => {
  assert.equal(markOf("human"), undefined);
  assert.equal(markOf("system"), undefined);
  const a = markOf("worker:abcd1234", { roles: [{ role: "worker", color: "slate" }] })!;
  assert.equal(a.color, roles.slate);
  assert.equal(a.fill, roleFill(roles.slate, ROLE_TINT));
  assert.equal(roleHex("worker"), markOf("worker:x")!.color);
});
