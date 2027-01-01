import assert from "node:assert/strict";
import { test } from "node:test";
import type { Message, Ticket } from "./model.ts";
import { dismissedOf, firstWords, needsYou } from "./needs.ts";

const PR = "https://github.com/o/r/pull/7";
const q = (id: string, text = "Which way?"): Message => ({ id, at: "2026-12-01T10:00:00Z", from: "worker:v", to: "room:ticket:w", type: "question", body: { text } });
const review = (id: string): Message => ({ id, at: "2026-12-01T10:05:00Z", from: "lead:v", to: "room:ticket:l", type: "propose-review", body: { verdict: "changes", text: "Fix the thing.\nMore.", pull_request: PR } });
const proposal = (id: string, ticket: string): Message => ({ id, at: "2026-12-01T10:10:00Z", from: "lead:v", to: "system", type: "propose-ticket", body: { id: ticket, title: "Add a thing", text: "x" } });
const t = (ticket: string, state: string, extra: Partial<Ticket> = {}): Ticket => ({ ticket, state, ...extra });
const none = new Set<string>();

test("a conversation's open requests are its questions, proposed reviews and proposed tickets, in time order", () => {
  const list = [t("w", "review", { pull_request: PR }), t("new", "draft")];
  const n = needsYou([q("01A"), review("01B"), proposal("01C", "new")], { dismissed: none, tickets: list });
  assert.deepEqual(n.map((x) => [x.id, x.kind, x.word, x.dismissable]), [["01A", "question", "question", false], ["01B", "review", "proposed review", true], ["01C", "ticket", "proposed ticket", true]]);
  assert.equal(n[1].text, "Fix the thing.");
  assert.equal(n[2].text, "Add a thing");
});

test("an answer clears a question; Post, a dismissal, a later proposal or leaving review clear a proposed review", () => {
  const list = [t("w", "review", { pull_request: PR })];
  const answer: Message = { id: "01D", from: "human", to: "room:ticket:w", type: "answer", re: "01A", body: { text: "x" } };
  assert.deepEqual(needsYou([q("01A"), answer], { dismissed: none }), []);
  const base = { dismissed: none, tickets: list };
  assert.equal(needsYou([review("01B")], base).length, 1);
  assert.equal(needsYou([review("01B")], { ...base, dismissed: new Set(["01B"]) }).length, 0);
  assert.equal(needsYou([review("01B")], { ...base, reviews: { enabled: true, tickets: list, posted: { "01B": { verdict: "changes", edited: false } }, post: async () => {} } }).length, 0);
  assert.deepEqual(needsYou([review("01B"), review("01E")], base).map((x) => x.id), ["01E"]);
  assert.equal(needsYou([review("01B")], { ...base, tickets: [t("w", "done", { pull_request: PR })] }).length, 0);
});

test("Queue and Discard end a proposed ticket's line: it is open only while its ticket is a draft", () => {
  const p = proposal("01C", "new");
  const open = (tickets: Ticket[]) => needsYou([p], { dismissed: none, tickets }).length;
  assert.equal(open([t("new", "draft")]), 1);
  assert.equal(open([t("new", "queued")]), 0, "queued");
  assert.equal(open([]), 0, "discarded: the file is gone");
  assert.equal(needsYou([p], { dismissed: new Set(["01C"]), tickets: [t("new", "draft")] }).length, 0, "dismissed");
});

test("a stopped ticket asks nothing, and a refused message is no request", () => {
  assert.deepEqual(needsYou([q("01A")], { dismissed: none, ticket: t("w", "cancelled") }), []);
  assert.deepEqual(needsYou([{ ...q("01A"), outcome: "refused" }], { dismissed: none }), []);
});

test("dismissals come from the ticket's events and from the stream", () => {
  const s = dismissedOf([{ event: "ask.dismissed", message: "01B" }, { event: "review.posted", proposal: "01X" }], new Set(["01Z"]));
  assert.deepEqual([...s].sort(), ["01B", "01Z"]);
});

test("first words are the first line, cut short", () => {
  assert.equal(firstWords("## Title\nrest"), "Title");
  assert.ok(firstWords("x".repeat(200)).length <= 80);
});

// A worker's conversation: its pull request ready for review, and the lead's proposed review of it.
const ready = (id: string, pr = PR, summary = "Adds the thing.\nMore."): Message => ({ id, at: "2026-12-01T09:00:00Z", from: "worker:v", to: "system", type: "ready-for-review", body: { pull_request: pr, head: "a".repeat(40), summary } });
const lead = { lead: "lead-1", messages: [] as Message[] };
for (const role of ["worker", "worker-local"]) {
  const w = t("w", "review", { pull_request: PR, role });
  const base = { ticket: w, dismissed: none, tickets: [w], delivers: true };
  test(`${role}: a ticket in review shows its pull request ready, with the summary's first words and no Dismiss`, () => {
    const n = needsYou([ready("01A")], base);
    assert.deepEqual(n.map((x) => [x.id, x.kind, x.word, x.text, x.dismissable]), [["01A", "ready", "Pull request #7 ready for review", "Adds the thing.", false]]);
    assert.equal(n[0].open?.url, PR);
  });
  test(`${role}: the request clears on a posted review, a merge, a newer ready-for-review`, () => {
    assert.equal(needsYou([ready("01A")], { ...base, events: [{ event: "review.posted", proposal: "01B" }] }).length, 0, "posted after it");
    assert.equal(needsYou([ready("01A")], { ...base, events: [{ event: "review.posted", proposal: "00Z" }] }).length, 1, "posted before it");
    assert.equal(needsYou([ready("01A")], { ...base, ticket: { ...w, state: "done" } }).length, 0, "merged");
    assert.equal(needsYou([ready("01A")], { ...base, ticket: { ...w, state: "in flight" } }).length, 0, "left review");
    assert.deepEqual(needsYou([ready("01A"), ready("01C")], base).map((x) => x.id), ["01C"], "replaced");
    assert.equal(needsYou([ready("01A")], { ...base, delivers: false }).length, 0, "not a pull-request role");
  });
  test(`${role}: the lead's proposed review of its pull request shows for Post, and posting clears both`, () => {
    const l = { ...lead, messages: [review("01B"), { ...review("01D"), body: { verdict: "approve", text: "Other.", pull_request: "https://github.com/o/r/pull/9" } }] };
    const n = needsYou([ready("01A")], { ...base, leads: [l] });
    assert.deepEqual(n.map((x) => [x.id, x.kind, x.dismissable, x.pane?.lead]), [["01A", "ready", false, undefined], ["01B", "review", true, "lead-1"]]);
    const posted = { enabled: true, tickets: [w], posted: { "01B": { verdict: "changes" as const, edited: false } }, post: async () => {} };
    assert.deepEqual(needsYou([ready("01A")], { ...base, leads: [l], reviews: posted, events: [{ event: "review.posted", proposal: "01B" }] }), [], "posted: both lines clear");
    assert.deepEqual(needsYou([ready("01A")], { ...base, leads: [l], dismissed: new Set(["01B"]) }).map((x) => x.id), ["01A"], "dismissed");
    assert.deepEqual(needsYou([ready("01E")], { ...base, leads: [l] }).map((x) => x.id), ["01E"], "a newer ready-for-review overtakes it");
    assert.equal(needsYou([], { ...base, leads: [l], ticket: { ...w, state: "in flight" } }).length, 0);
    assert.equal(needsYou([ready("01A")], { ...base, delivers: false, leads: [l] }).length, 0);
  });
}
