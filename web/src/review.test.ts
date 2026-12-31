import test from "node:test";
import assert from "node:assert/strict";
import { GITHUB_CHOICE, asReview, copyAndOpen, copyText, latestReview, postedOf, postingFor, reviewedCommit } from "./review.ts";
import type { Message, Ticket } from "./model.ts";

const PR = "https://github.com/o/r/pull/3";
const T = "https://github.com/o/work/blob/HEAD/tickets/t1.md";
const rev = (id: string, verdict: string, text: string, refs = [PR, T]): Message => ({ id, at: "2026-12-04T10:00:00Z", from: "lead:v1", to: "human", type: "propose-review", refs, body: { pull_request: PR, verdict, text } });
const ticket: Ticket = { ticket: "t1", state: "review", pull_request: PR, work: "https://github.com/o/work" };

test("the latest review of a ticket in review, and none otherwise", () => {
  const log = [rev("01", "changes", "first"), rev("02", "approve", "Reviewed commit abc1234: fine"), { ...rev("03", "approve", "other", [T.replace("t1", "t2")]), body: { pull_request: "https://github.com/o/r/pull/4", verdict: "approve", text: "other" } }];
  assert.equal(latestReview(log, ticket)?.text, "Reviewed commit abc1234: fine");
  assert.equal(latestReview(log, ticket)?.verdict, "approve");
  assert.equal(latestReview(log, { ...ticket, state: "in-flight" }), undefined);
  assert.equal(latestReview([], ticket), undefined);
});

test("a malformed or refused proposal is not a review", () => {
  assert.equal(asReview({ ...rev("1", "merge", "x") }), undefined);
  assert.equal(asReview({ ...rev("1", "approve", "x"), outcome: "refused" }), undefined);
  assert.equal(asReview({ ...rev("1", "approve", "x"), type: "note" }), undefined);
});

test("the commit is shown only when the text names it", () => {
  assert.equal(reviewedCommit("Reviewed commit abc1234 of the branch"), "abc1234");
  assert.equal(reviewedCommit("Reviewed `0123456789abcdef`."), "0123456789abcdef");
  assert.equal(reviewedCommit("Looks fine."), undefined);
});

test("the button copies the text and opens the pull request in a new tab", async () => {
  const done: string[] = [];
  const r = asReview(rev("1", "approve", "All good."))!;
  const got = await copyAndOpen(r, { writeText: async (t) => void done.push(`copy:${t}`), open: (u) => void done.push(`open:${u}`) });
  assert.equal(got, "copied");
  assert.deepEqual(done, ["copy:All good.", `open:${PR}`]);
});

test("a copy that fails still opens the page, and says so", async () => {
  const done: string[] = [];
  const r = asReview(rev("1", "approve", "x"))!;
  const got = await copyAndOpen(r, { writeText: async () => { throw new Error("denied"); }, open: (u) => void done.push(u) });
  assert.equal(got, "copy-failed");
  assert.deepEqual(done, [PR]);
});

test("with no navigator.clipboard (plain http) the text is copied the old way", async () => {
  const copied: string[] = [];
  await copyText("the review", { execCopy: (t) => (copied.push(t), true) });
  assert.deepEqual(copied, ["the review"]);
});

test("a clipboard comes first, and one that throws falls back", async () => {
  const log: string[] = [];
  await copyText("a", { clipboard: { writeText: async (t) => void log.push(`clip:${t}`) }, execCopy: () => (log.push("exec"), true) });
  await copyText("b", { clipboard: { writeText: async () => { throw new Error("denied"); } }, execCopy: (t) => (log.push(`exec:${t}`), true) });
  assert.deepEqual(log, ["clip:a", "exec:b"]);
});

test("nothing to copy with fails, so the button says so", async () => {
  await assert.rejects(copyText("x", { execCopy: () => false }));
});

test("the message says which review to choose on GitHub", () => {
  assert.deepEqual(GITHUB_CHOICE, { approve: "Approve", changes: "Request changes", comment: "Comment" });
});

test("the commit is the proposal's, else the one the text names", () => {
  const withCommit = { ...rev("1", "approve", "Looks fine."), body: { pull_request: PR, verdict: "approve", text: "Looks fine.", commit: "A1B2C3D" } };
  assert.equal(asReview(withCommit)?.commit, "A1B2C3D");
  assert.equal(asReview(withCommit)?.commitInProposal, true);
  const named = asReview(rev("2", "approve", "Reviewed commit abc1234: fine"))!;
  assert.deepEqual([named.commit, named.commitInProposal], ["abc1234", false]);
  assert.equal(asReview({ ...withCommit, body: { ...withCommit.body, commit: "not-a-sha" } })?.commitInProposal, false);
});

test("review.posted events say which proposals were posted, with their verdict", () => {
  const got = postedOf([
    { event: "ticket.state" },
    { event: "review.posted", at: "2026-12-04T11:00:00Z", ticket: "t1", proposal: "01P", verdict: "changes", edited: true, via: "viewer", review: "https://github.com/o/r/pull/3#pullrequestreview-5" },
    { event: "review.posted", proposal: "01Q", verdict: "merge" },
  ]);
  assert.deepEqual(Object.keys(got), ["01P"]);
  assert.deepEqual(got["01P"], { verdict: "changes", edited: true, at: "2026-12-04T11:00:00Z", url: "https://github.com/o/r/pull/3#pullrequestreview-5" });
  assert.deepEqual(postedOf(undefined), {});
});

test("Post is offered on the latest proposal of a ticket in review, when enabled and not yet posted", async () => {
  const calls: unknown[][] = [];
  const p = { enabled: true, tickets: [ticket], posted: {}, post: async (...a: unknown[]) => void calls.push(a) } as never as Parameters<typeof postingFor>[2];
  const first = asReview(rev("01", "changes", "first"))!;
  const second = asReview(rev("02", "approve", "second"))!;
  const log = [rev("01", "changes", "first"), rev("02", "approve", "second")];
  assert.equal(postingFor(second, log, p).can, true);
  assert.equal(postingFor(first, log, p).can, false, "replaced by a later proposal");
  assert.equal(postingFor(second, log, { ...p, enabled: false }).can, false);
  assert.equal(postingFor(second, log, { ...p, tickets: [{ ...ticket, state: "in-flight" }] }).can, false);
  assert.equal(postingFor(second, log, { ...p, posted: { "02": { verdict: "approve", edited: false } } }).can, false);
  await postingFor(second, log, p).post("comment", "x");
  assert.deepEqual(calls, [["t1", "02", "comment", "x"]]);
});
