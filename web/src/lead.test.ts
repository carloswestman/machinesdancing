import assert from "node:assert/strict";
import { test } from "node:test";
import { leadRoles, hasLeadTab, runningLeads, leadProposed, leadId, leadLine, leadRole, leadStatus, isLeadTicket, runningLead, slotLine, startBody, withoutRunningLead } from "./lead.ts";
import type { Agent, Ticket } from "./model.ts";

const choices = { roles: [{ role: "worker", repos: ["o/r"], delivers: "pull-request" }, { role: "lead", repos: ["o/r"], delivers: "messages" }] };
const agent = (o: Partial<Agent> = {}): Agent => ({ role: "lead", vm: "vm1", status: "active", turns: 3, tokens: 1500, in_turn: false, budget: { turns: 60, tokens: 10_000_000 }, ...o });
const lead = (o: Partial<Ticket> = {}): Ticket => ({ ticket: "lead-1203-2031", title: "Zoom", state: "in-flight", role: "lead", agents: [agent()], ...o });
const work = (o: Partial<Ticket> = {}): Ticket => ({ ticket: "w1", state: "in-flight", role: "worker", agents: [], ...o });

test("the lead's role is the one that delivers messages", () => {
  assert.equal(leadRole(choices), "lead");
  assert.equal(leadRole({ roles: [{ role: "worker", repos: [] }] }), undefined);
  assert.equal(leadRole(undefined), undefined);
});

test("the id is UTC month, day, hour and minute", () => {
  assert.equal(leadId(new Date(Date.UTC(2026, 11, 3, 20, 31))), "lead-1203-2031");
  assert.equal(leadId(new Date(Date.UTC(2026, 0, 9, 5, 7))), "lead-0109-0507");
});

test("Start writes a queued ticket for the lead's role: title from the first line, text as the task", () => {
  const b = startBody("\n  Fix the graph jumping in replay\nand let me zoom", choices, new Date(Date.UTC(2026, 11, 3, 20, 31)))!;
  assert.deepEqual(b, { id: "lead-1203-2031", title: "Fix the graph jumping in replay", text: "Fix the graph jumping in replay\nand let me zoom", role: "lead", state: "queued" });
  assert.match(b.id, /^[a-z0-9][a-z0-9-]*$/);
  assert.equal(startBody("   ", choices), undefined, "nothing to say");
  assert.equal(startBody("x", { roles: [{ role: "worker", repos: [] }] }), undefined, "no lead role");
  assert.ok(startBody("a".repeat(300), choices)!.title.length <= 80);
});

test("the running lead is found by role, and left out of the open list", () => {
  const list = [work(), lead(), lead({ ticket: "lead-old", state: "cancelled" }), lead({ ticket: "lead-draft", state: "draft" })];
  assert.equal(runningLead(list, choices)?.ticket, "lead-1203-2031");
  assert.deepEqual(withoutRunningLead(list, choices).map((t) => t.ticket), ["w1", "lead-old", "lead-draft"]);
  assert.equal(runningLead([lead({ state: "queued", agents: [] })], choices)?.ticket, "lead-1203-2031", "queued is starting");
  assert.equal(runningLead([work()], choices), undefined);
  assert.equal(isLeadTicket(lead({ state: "done" }), choices), true, "a finished lead is still a lead");
  assert.equal(isLeadTicket(work(), choices), false);
  assert.equal(isLeadTicket(lead(), undefined), true, "by name when the roles aren't known");
});

test("a parked lead says parked, with the policy key", () => {
  const l = lead({ agents: [agent({ status: "parked", parked_since: "2026-12-17T17:42:00Z", parked_reason: "in-flight" })] });
  assert.equal(leadStatus(l), "parked");
  assert.equal(leadLine(l), "parked · in-flight · turns 3 of 60 · tokens 1,500 of 10,000,000");
});

test("its state in a line: starting, thinking, asking, idle, with turns and tokens against the budget", () => {
  assert.equal(leadLine(lead({ state: "queued", agents: [] })), "Starting the lead…");
  assert.equal(leadStatus(lead({ agents: [agent({ in_turn: true })] })), "thinking");
  assert.equal(leadStatus(lead({ agents: [agent({ waiting_for_answer: "Q1" })] })), "asking");
  assert.equal(leadStatus(lead()), "idle");
  assert.equal(leadLine(lead()), "idle: waiting for a note · turns 3 of 60 · tokens 1,500 of 10,000,000");
  assert.match(leadLine(lead({ agents: [agent({ waiting_for_answer: "Q1" })] })), /^waiting for you/);
  assert.match(leadLine(lead({ agents: [agent({ in_turn: true })] })), /^thinking/);
  assert.match(leadLine(lead({ state: "blocked", reason: "budget-turns" })), /^blocked · budget-turns/);
});

test("what it proposed is every ticket with its origin, in any state: drafts, then open, then finished", () => {
  const d = (id: string, origin: string | null, state = "draft", finished?: string): Ticket => ({ ticket: id, state, origin, finished });
  const list = [d("a", "lead:vm1", "done", "2026-01-01T00:00:00Z"), d("b", "lead:vm2"), d("c", "worker:vm1"), d("e", null), d("f", "lead:vm1", "queued"), d("g", "lead:vm1"), d("h", "lead:vm1", "cancelled", "2026-02-01T00:00:00Z")];
  assert.deepEqual(leadProposed(list, lead()).map((t) => t.ticket), ["g", "f", "h", "a"]);
  assert.deepEqual(leadProposed(list, lead({ agents: [] })), []);
});

test("the slot line: the slot it holds, the queue, and the hint only when something waits", () => {
  assert.equal(slotLine(undefined, undefined), undefined);
  assert.equal(slotLine({ max: 2, used: 1 }, []), "holds 1 of 2 slots");
  assert.equal(slotLine({ max: 2, used: 2 }, undefined), "holds 1 of 2 slots");
  assert.equal(slotLine({ max: null, used: 1 }, []), "holds 1 slot");
  assert.equal(slotLine({ max: 2, used: 2 }, ["a"]), "holds 1 of 2 slots · 1 ticket queued · Close the lead to free its slot");
  assert.equal(slotLine({ max: 2, used: 2 }, ["a", "b", "c"]), "holds 1 of 2 slots · 3 tickets queued · Close the lead to free its slot");
});

const two = { roles: [{ role: "builder", repos: ["o/r"], delivers: "pull-request" }, { role: "coordinator", repos: ["o/r"], delivers: "messages" }, { role: "planner", repos: ["o/r"], delivers: "messages" }] };

test("every role that delivers messages has its own lead, by what it delivers and not by name", () => {
  assert.deepEqual(leadRoles(two), ["coordinator", "planner"]);
  assert.deepEqual(leadRoles(undefined), []);
  const list = [lead({ ticket: "c1", role: "coordinator" }), lead({ ticket: "p1", role: "planner" }), work({ role: "builder" }), lead({ ticket: "old", role: "planner", state: "done" })];
  assert.deepEqual(runningLeads(list, two).map((t) => t.ticket), ["c1", "p1"]);
  assert.equal(runningLead(list, two, "planner")?.ticket, "p1");
  assert.equal(runningLead(list, two, "coordinator")?.ticket, "c1");
  assert.deepEqual(withoutRunningLead(list, two).map((t) => t.ticket), ["w1", "old"]);
  assert.equal(isLeadTicket(lead({ role: "lead" }), { roles: [...two.roles, { role: "lead", repos: [], delivers: "pull-request" }] }), false, "a role called lead that delivers a pull request");
  // Start is for the role asked.
  assert.equal(startBody("hi", two, new Date(Date.UTC(2026, 11, 3, 20, 31)), "planner")?.role, "planner");
  assert.equal(startBody("hi", two, new Date(Date.UTC(2026, 11, 3, 20, 31)), "planner")?.id, "planner-1203-2031");
  assert.equal(startBody("hi", choices, new Date(Date.UTC(2026, 11, 3, 20, 31)))?.id, "lead-1203-2031");
});

test("the Lead tab is hidden only when the instance is known to have no messages role", () => {
  assert.equal(hasLeadTab(undefined), true);
  assert.equal(hasLeadTab(two), true);
  assert.equal(hasLeadTab({ roles: [{ role: "builder", repos: [] }] }), false);
});
