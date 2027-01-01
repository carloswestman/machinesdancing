import test from "node:test";
import assert from "node:assert/strict";
import { pageOf, parse, split, switchPath, withInstance } from "./route.ts";
import { apiPath, pagePath, setInstance } from "./instance.ts";

test("pages live under /i/<name>/", () => {
  assert.deepEqual(parse("/i/a/"), { page: "home", instance: "a" });
  assert.deepEqual(parse("/i/a"), { page: "home", instance: "a" });
  assert.deepEqual(parse("/i/a/tickets"), { page: "tickets", instance: "a" });
  assert.deepEqual(parse("/i/a/tickets/t%201"), { page: "ticket", id: "t 1", instance: "a" });
  assert.deepEqual(parse("/i/b/lead"), { page: "lead", instance: "b" });
  assert.deepEqual(parse("/i/b/dashboard"), { page: "dashboard", instance: "b" });
  assert.deepEqual(parse("/i/b/instance"), { page: "instance", instance: "b" });
  // The old paths have no instance: the app replaces them.
  assert.deepEqual(parse("/tickets/t1"), { page: "ticket", id: "t1" });
  assert.deepEqual(parse("/tickets/schedules/quality-check"), { page: "schedule", name: "quality-check" });
  assert.deepEqual(parse("/i/a/tickets/schedules/q%2Dc/"), { page: "schedule", name: "q-c", instance: "a" });
  assert.equal(pageOf({ page: "schedule", name: "qc" }), "/tickets/schedules/qc");
  assert.equal(switchPath({ page: "schedule", name: "qc" }, "b"), "/i/b/tickets");
  assert.deepEqual(parse("/"), { page: "home" });
  assert.deepEqual(split("/i/a%20b/tickets"), { instance: "a b", rest: "/tickets" });
  assert.deepEqual(split("/i/%E0%A4%A/x"), { rest: "/i/%E0%A4%A/x" });
});

test("an old address is replaced by the same page under an instance", () => {
  assert.equal(withInstance("/", "a"), "/i/a/");
  assert.equal(withInstance("/tickets", "a"), "/i/a/tickets");
  assert.equal(withInstance("/tickets/t1", "b"), "/i/b/tickets/t1");
  assert.equal(withInstance("/i/gone/lead", "a"), "/i/a/lead");
});

test("a switch keeps the page and drops what belongs to the other instance", () => {
  assert.equal(switchPath(parse("/i/a/tickets"), "b"), "/i/b/tickets");
  assert.equal(switchPath(parse("/i/a/"), "b"), "/i/b/");
  assert.equal(switchPath(parse("/i/a/lead"), "b"), "/i/b/lead");
  assert.equal(switchPath(parse("/i/a/dashboard"), "b"), "/i/b/dashboard");
  // A ticket is one instance's: the other's tickets, not a ticket of that id.
  assert.equal(switchPath(parse("/i/a/tickets/t1"), "b"), "/i/b/tickets");
  assert.equal(pageOf(parse("/i/a/tickets/t1")), "/tickets/t1");
});

test("routes and addresses are under the instance shown", () => {
  setInstance("");
  assert.equal(apiPath("/tickets"), "/api/tickets");
  assert.equal(pagePath("/tickets"), "/tickets");
  setInstance("a b");
  assert.equal(apiPath("/tickets?finished=20"), "/api/i/a%20b/tickets?finished=20");
  assert.equal(pagePath("/"), "/i/a%20b/");
  assert.equal(pagePath("/tickets/t1"), "/i/a%20b/tickets/t1");
  setInstance("");
});

test("the console's address names a conversation, and the Lead tab's address redirects to it", async () => {
  const { parse, redirectOf, switchPath } = await import("./route.ts");
  assert.deepEqual(parse("/i/a/messages"), { page: "messages", instance: "a" });
  assert.deepEqual(parse("/i/a/messages/lead-1203-2031"), { page: "messages", conversation: "lead-1203-2031", instance: "a" });
  assert.equal(redirectOf(parse("/i/a/lead")), "/messages");
  assert.equal(redirectOf(parse("/i/a/messages")), undefined);
  // A conversation is one instance's: choosing another goes to its list.
  assert.equal(switchPath(parse("/i/a/messages/lead-1"), "b"), "/i/b/messages");
});

test("a ticket's address follows its life: a document before it starts, a conversation after", async () => {
  const { parse, redirectOf } = await import("./route.ts");
  const { pagePath } = await import("./instance.ts");
  const tk = (ticket: string, state: string, more: object = {}) => ({ ticket, state, ...more }) as never;
  const list = [tk("t 1", "in-flight", { agents: [{ role: "worker", vm: "v" }] }), tk("d1", "draft"), tk("q1", "queued"), tk("old", "done"), tk("ran", "done", { turns: 3 })];
  // A started ticket's /tickets/<id> goes to its conversation, keeping the instance and the id.
  const r = parse("/i/alpha/tickets/t%201");
  assert.equal(redirectOf(r, list), "/messages/t%201");
  assert.equal(pagePath(redirectOf(r, list)!, r.instance), "/i/alpha/messages/t%201");
  assert.equal(redirectOf(parse("/tickets/ran"), list), "/messages/ran");
  // A document ticket's stays.
  for (const id of ["d1", "q1", "old"]) assert.equal(redirectOf(parse(`/tickets/${id}`), list), undefined, id);
  // /messages/<id> of a document goes to /tickets/<id>; a conversation's stays.
  for (const id of ["d1", "q1", "old"]) assert.equal(redirectOf(parse(`/i/a/messages/${id}`), list), `/tickets/${id}`, id);
  assert.equal(redirectOf(parse("/messages/t%201"), list), undefined);
  assert.equal(redirectOf(parse("/messages/ran"), list), undefined);
  // The list isn't known yet: nothing moves. An id nobody has goes to the conversation, which says there is no such ticket.
  assert.equal(redirectOf(parse("/tickets/d1")), undefined);
  assert.equal(redirectOf(parse("/messages/d1")), undefined);
  assert.equal(redirectOf(parse("/i/beta/tickets/nope"), list), "/messages/nope");
  assert.equal(redirectOf(parse("/i/alpha/tickets"), list), undefined);
  assert.equal(redirectOf(parse("/messages"), list), undefined);
});

test("?read keeps a ticket that started on its document, for any state", async () => {
  const { parse, redirectOf } = await import("./route.ts");
  const started = [{ ticket: "w", state: "in-flight" }] as never;
  assert.equal(redirectOf(parse("/tickets/w"), started), "/messages/w");
  assert.equal(redirectOf(parse("/tickets/w"), started, undefined, true), undefined);
  assert.equal(redirectOf(parse("/i/a/tickets/w"), [{ ticket: "w", state: "done" }] as never, undefined, true), undefined);
});
