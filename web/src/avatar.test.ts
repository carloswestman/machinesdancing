import test from "node:test";
import assert from "node:assert/strict";
import { avatarOf, avatarSpec, deliversOf, hash } from "./avatar.ts";
import { avatarInks, leadTiles, workerTile } from "./style/tokens.ts";

const key = (s: ReturnType<typeof avatarSpec>) => s.cells.map((r) => r.map((c) => (c ? 1 : 0)).join("")).join("/");

test("the same ticket id always gives the same avatar; different ids give different patterns", () => {
  assert.deepEqual(avatarSpec("retry-uploader", "pull-request"), avatarSpec("retry-uploader", "pull-request"));
  const ids = ["retry-uploader", "fix-login", "role-colors", "web-avatars", "m1-done", "barre-reconnect", "worker-needs-you", "lead-demo"];
  const patterns = new Set(ids.map((i) => key(avatarSpec(i, "pull-request"))));
  assert.equal(patterns.size, ids.length, "a handful of ids, a handful of patterns");
});

test("the pattern is a 5×5 grid mirrored left to right in a 7×7 grid with a one-cell margin, never blank", () => {
  for (const id of ["a", "b", "c", "demo", "x-1", "x-2"]) {
    const { cells } = avatarSpec(id, "pull-request");
    assert.equal(cells.length, 7);
    for (let i = 0; i < 7; i++) {
      assert.equal(cells[i].length, 7);
      assert.equal(cells[0][i], false, "top margin");
      assert.equal(cells[6][i], false, "bottom margin");
      assert.equal(cells[i][0], false, "left margin");
      assert.equal(cells[i][6], false, "right margin");
      for (let c = 0; c < 7; c++) assert.equal(cells[i][c], cells[i][6 - c], "mirrored");
    }
    assert.ok(cells.flat().some(Boolean));
  }
});

test("workers get the neutral tile and one of the inks; leads get a two-colour tile", () => {
  for (const id of ["a", "b", "c", "d", "e", "f", "g", "h"]) {
    const w = avatarSpec(id, "pull-request");
    assert.equal(w.tile, workerTile);
    assert.ok((avatarInks as readonly string[]).includes(w.pattern));
    const l = avatarSpec(id, "messages");
    assert.notEqual(l.tile, workerTile);
    assert.ok(leadTiles.some((t) => t.tile === l.tile && t.pattern === l.pattern));
    assert.deepEqual(l.cells, w.cells, "the pattern is the ticket's, whatever the role");
  }
  assert.ok(new Set(["a", "b", "c", "d", "e", "f", "g", "h"].map((i) => avatarSpec(i, "pull-request").pattern)).size > 2, "the hash spreads over the inks");
});

test("the look follows what a role delivers, never its name", () => {
  const choices = { roles: [{ role: "coordinator", delivers: "messages" }, { role: "lead", delivers: "pull-request" }] };
  assert.equal(deliversOf("coordinator", choices), "messages");
  assert.equal(deliversOf("lead", choices), "pull-request");
  assert.equal(deliversOf("lead"), "messages", "until the roles are known, the conventional name");
  assert.equal(deliversOf("worker"), "pull-request");
});

test("avatarOf: the human is a circle, the system has none, an agent is seeded from its ticket and not its VM", () => {
  assert.deepEqual(avatarOf("human"), { kind: "human" });
  assert.equal(avatarOf("system"), undefined);
  assert.equal(avatarOf("room:ticket:x"), undefined);
  const tickets = [{ ticket: "t-1", agents: [{ vm: "a1b2c3d4", role: "worker" }] }];
  const before = avatarOf("worker:a1b2c3d4", { tickets });
  assert.deepEqual(before, { kind: "agent", seed: "t-1", delivers: "pull-request" });
  // A restarted VM on the same ticket keeps the avatar.
  const after = avatarOf("worker:ffff0000", { tickets: [{ ticket: "t-1", agents: [{ vm: "ffff0000", role: "worker" }] }] });
  assert.deepEqual(after, before);
  // A VM no longer on a ticket: the conversation's ticket, and never the VM.
  assert.equal((avatarOf("worker:deadbeef", { tickets, fallback: "t-9" }) as { seed: string }).seed, "t-9");
  assert.equal((avatarOf("worker:deadbeef", { tickets }) as { seed: string }).seed, "worker");
});

test("the hash is FNV-1a", () => {
  assert.equal(hash(""), 0x811c9dc5);
  assert.equal(hash("a"), 0xe40c292c);
});
