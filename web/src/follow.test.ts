import assert from "node:assert/strict";
import { test } from "node:test";
import { followable, followChoices, followedBy, followingNow, MAX_FOLLOWERS } from "./follow.ts";
import { followTicket, unfollowTicket } from "./write.ts";
import type { Agent, Ticket } from "./model.ts";

const choices = { roles: [{ role: "worker", repos: ["o/r"], delivers: "pull-request" }, { role: "lead", repos: ["o/r"], delivers: "messages" }] };
const agent = (o: Partial<Agent> = {}): Agent => ({ role: "lead", vm: "vm1", status: "active", turns: 1, tokens: 1, in_turn: false, budget: { turns: 60, tokens: 1 }, ...o });
const lead = (o: Partial<Ticket> = {}): Ticket => ({ ticket: "lead-1", title: "Planning", state: "in-flight", role: "lead", agents: [agent()], ...o });
const work = (o: Partial<Ticket> = {}): Ticket => ({ ticket: "w-1", title: "Fix it", state: "in-flight", role: "worker", agents: [], ...o });

test("Follow with offers the running leads, not the ticket itself nor one that already follows", () => {
  const list = [work(), lead(), lead({ ticket: "lead-2", title: "Review" }), lead({ ticket: "lead-old", state: "cancelled" })];
  assert.deepEqual(followChoices(list, work(), choices).map((t) => t.ticket), ["lead-1", "lead-2"]);
  assert.deepEqual(followChoices(list, work({ followers: ["lead-1"] }), choices).map((t) => t.ticket), ["lead-2"]);
  // A lead ticket can be followed by another lead, but not by itself.
  assert.deepEqual(followChoices(list, list[1], choices).map((t) => t.ticket), ["lead-2"]);
  // A lead that has no agent yet can't follow.
  assert.deepEqual(followChoices([work(), lead({ state: "queued", agents: [] })], work(), choices), []);
});

test("nothing is offered for a draft, a finished or invalid ticket, or one with the most followers", () => {
  const list = [lead()];
  for (const t of [work({ state: "draft" }), work({ state: "done" }), work({ state: "cancelled" }), work({ error: "bad" })]) {
    assert.equal(followable(t), false, t.state);
    assert.deepEqual(followChoices(list, t, choices), []);
  }
  const full = work({ followers: ["a", "b", "c"] });
  assert.equal(full.followers!.length, MAX_FOLLOWERS);
  assert.deepEqual(followChoices(list, full, choices), []);
});

test("the following leads are named, and one whose lead ticket ended is marked", () => {
  const list = [work(), lead(), lead({ ticket: "lead-0", title: "Old", state: "done" })];
  assert.deepEqual(followingNow(list, work({ followers: ["lead-1", "lead-0", "gone"] }), choices), [
    { lead: "lead-1", title: "Planning", ended: false },
    { lead: "lead-0", title: "Old", ended: true },
    { lead: "gone", title: "gone", ended: true },
  ]);
  assert.deepEqual(followingNow(list, work(), choices), []);
});

test("a lead lists the tickets it follows by title", () => {
  const list = [work(), lead({ follows: ["w-1", "w-9"] })];
  assert.deepEqual(followedBy(list, list[1]), [{ ticket: "w-1", title: "Fix it", state: "in-flight" }, { ticket: "w-9", title: "w-9", state: undefined }]);
  assert.deepEqual(followedBy(list, work()), []);
});

test("following and stopping are POSTs of the lead to the ticket's routes", async () => {
  const calls: { path: string; body: string }[] = [];
  const real = globalThis.fetch;
  globalThis.fetch = (async (path: string, init?: RequestInit) => {
    if (path === "/api/session") return new Response(JSON.stringify({ token: "T" }), { status: 200 });
    calls.push({ path, body: String(init?.body) });
    return new Response(JSON.stringify({ ticket: "w-1", lead: "lead-1" }), { status: 200 });
  }) as typeof fetch;
  try {
    await followTicket("w-1", "lead-1");
    await unfollowTicket("w-1", "lead-1");
  } finally {
    globalThis.fetch = real;
  }
  assert.deepEqual(calls, [
    { path: "/api/tickets/w-1/follow", body: '{"lead":"lead-1"}' },
    { path: "/api/tickets/w-1/unfollow", body: '{"lead":"lead-1"}' },
  ]);
});

test("+ lead on a pull request ready for review shows only when no lead follows and one is running", async () => {
  const { followOffered } = await import("./follow.ts");
  const w = { ticket: "w", state: "review", role: "worker-local", agents: [{ role: "worker-local", vm: "v" }] } as never;
  const lead = { ticket: "l", state: "in flight", role: "lead", agents: [{ role: "lead", vm: "x" }] } as never;
  assert.equal(followOffered(w, [w, lead], choices), true);
  assert.equal(followOffered(w, [w], choices), false, "no lead running");
  assert.equal(followOffered({ ...(w as object), followers: ["l"] } as never, [w, lead], choices), false, "one follows");
});
