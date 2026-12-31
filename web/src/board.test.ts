import test from "node:test";
import assert from "node:assert/strict";
import { board, leadsWord } from "./board.ts";
import type { Ticket } from "./model.ts";

const choices = { roles: [{ role: "worker", repos: [], delivers: "pr" }, { role: "lead", repos: [], delivers: "messages" }] };
const t = (ticket: string, state: string, more: Partial<Ticket> = {}): Ticket => ({ ticket, state, ...more }) as Ticket;

test("the board groups tickets, queued in queue order, finished newest first", () => {
  const list = [
    t("d2", "draft"),
    t("d1", "draft", { origin: "worker:ab" }),
    t("q-a", "queued"),
    t("q-b", "queued"),
    t("q-c", "queued"),
    t("run", "in-flight"),
    t("rev", "review"),
    t("old", "done", { finished: "2026-01-01T00:00:00Z" }),
    t("new", "cancelled", { finished: "2026-02-01T00:00:00Z" }),
  ];
  const b = board(list, ["q-c", "q-a"], choices);
  assert.deepEqual(b.drafts.map((x) => x.ticket), ["d1", "d2"]);
  // q-b isn't in the queue the regisseur reports: it goes last.
  assert.deepEqual(b.queued.map((x) => x.ticket), ["q-c", "q-a", "q-b"]);
  assert.deepEqual(b.running.map((x) => x.ticket).sort(), ["rev", "run"]);
  assert.deepEqual(b.finished.map((x) => x.ticket), ["new", "old"]);
  assert.equal(b.leads, 0);
});

test("leads are only a count, and a finished lead isn't one", () => {
  const role = "lead";
  const list = [t("l1", "in-flight", { role }), t("l2", "queued", { role }), t("l3", "done", { role, finished: "2026-01-01T00:00:00Z" }), t("w", "in-flight", { role: "worker" })];
  const b = board(list, ["l2"], choices);
  assert.equal(b.leads, 2);
  assert.deepEqual(b.running.map((x) => x.ticket), ["w"]);
  assert.deepEqual(b.queued, []);
  assert.equal(leadsWord(1), "1 lead running");
  assert.equal(leadsWord(2), "2 leads running");
});
