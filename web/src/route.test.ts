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

test("the old ticket page's address redirects to the conversation, keeping the instance and the id", async () => {
  const { parse, redirectOf } = await import("./route.ts");
  const { pagePath } = await import("./instance.ts");
  const r = parse("/i/alpha/tickets/t%201");
  assert.equal(redirectOf(r), "/messages/t%201");
  assert.equal(pagePath(redirectOf(r)!, r.instance), "/i/alpha/messages/t%201");
  // An id nobody has still goes to the conversation, which says there is no such ticket.
  assert.equal(redirectOf(parse("/i/beta/tickets/nope")), "/messages/nope");
  assert.equal(redirectOf(parse("/i/alpha/tickets")), undefined);
});
