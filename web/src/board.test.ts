import test from "node:test";
import assert from "node:assert/strict";
import { board, leadsWord, pageFor, started, ticketPath, ordinal, queuePlace } from "./board.ts";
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

test("which page a ticket has: a document until it starts, a conversation after", () => {
  const agents = [{ role: "worker", vm: "v1" }] as never;
  const room = [{ name: "ticket:r1" }];
  assert.equal(pageFor(t("a", "draft")), "document");
  assert.equal(pageFor(t("a", "queued")), "document");
  assert.equal(pageFor(t("a", "in-flight", { agents })), "conversation");
  assert.equal(pageFor(t("a", "review", { agents })), "conversation");
  assert.equal(pageFor(t("a", "blocked", { agents })), "conversation");
  assert.equal(pageFor(t("a", "done")), "document", "finished without ever starting");
  assert.equal(pageFor(t("a", "cancelled")), "document");
  assert.equal(pageFor(t("a", "done", { turns: 4 })), "conversation");
  assert.equal(pageFor(t("a", "cancelled", { tokens: 10 })), "conversation");
  assert.equal(pageFor(t("a", "done"), room), "document", "another ticket's room");
  assert.equal(pageFor(t("r1", "done"), room), "conversation", "its room");
  assert.equal(pageFor(t("r1", "cancelled"), room), "conversation");
  assert.equal(pageFor(t("a", "draft", { agents })), "document");
  assert.equal(started(t("a", "queued")), false);
  assert.equal(pageFor(t("a", "in-flight")), "conversation", "running with no agent listed yet");
});

test("a ticket's link goes to its page; ?edit only on a document", () => {
  assert.equal(ticketPath(t("d 1", "draft")), "/tickets/d%201");
  assert.equal(ticketPath(t("d1", "draft"), undefined, { edit: true }), "/tickets/d1?edit");
  assert.equal(ticketPath(t("q1", "queued")), "/tickets/q1");
  assert.equal(ticketPath(t("r", "in-flight")), "/messages/r");
  assert.equal(ticketPath(t("r", "in-flight"), undefined, { edit: true }), "/messages/r");
  assert.equal(ticketPath(t("o", "done", { turns: 1 })), "/messages/o");
  // The same link of a draft that has started opens its conversation.
  assert.equal(ticketPath(t("s", "draft", { agents: [{} as never] })), "/tickets/s");
  assert.equal(ticketPath("x"), "/messages/x");
});

test("a queued ticket's place in words", () => {
  assert.deepEqual([1, 2, 3, 4, 11, 12, 13, 21, 22, 23, 101, 111].map(ordinal), ["1st", "2nd", "3rd", "4th", "11th", "12th", "13th", "21st", "22nd", "23rd", "101st", "111th"]);
  assert.equal(queuePlace("b", ["a", "b"]), "2nd in the queue");
  assert.equal(queuePlace("c", ["a", "b"]), undefined);
  assert.equal(queuePlace("c"), undefined);
});
