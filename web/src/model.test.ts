import test from "node:test";
import assert from "node:assert/strict";
import { formatWait, ulidTime, waiting, attention, bodyText, feedItem, endpoints, mergeMessages, openQuestions, related, safeUrl, sortTickets, splitTickets, type Message, type Ticket } from "./model.ts";

const agent = (o: object = {}) => ({ role: "worker", vm: "vmA", status: "active", turns: 1, tokens: 10, in_turn: false, ...o });

test("a question waiting outranks blocked, which outranks active, which outranks the rest", () => {
  const ts: Ticket[] = [
    { ticket: "d", state: "queued" },
    { ticket: "c", state: "in-flight", agents: [agent({ in_turn: true })] },
    { ticket: "b", state: "blocked", agents: [agent({ status: { blocked: { reason: "x" } } })] },
    { ticket: "a", state: "in-flight", agents: [agent({ waiting_for_answer: "01Q" })] },
  ];
  assert.deepEqual(sortTickets(ts).map((t) => t.ticket), ["a", "b", "c", "d"]);
  assert.equal(attention(ts[2]), "blocked");
});

test("only https URLs are links", () => {
  assert.equal(safeUrl("https://github.com/x/y/pull/1"), "https://github.com/x/y/pull/1");
  for (const bad of ["javascript:alert(1)", "http://x", "data:text/html,x", "//x", "", 3, null]) assert.equal(safeUrl(bad), undefined);
});

test("body text is text, and other bodies are shown as JSON, not markup", () => {
  assert.equal(bodyText({ id: "1", from: "a", type: "t", body: { text: "<b>hi</b>" } }), "<b>hi</b>");
  assert.equal(bodyText({ id: "1", from: "a", type: "t", body: { n: 1 } }), '{\n  "n": 1\n}');
});

const m = (id: string, from: string, to: string, type: string, extra: object = {}): Message => ({ id, from, to, type, ...extra });

test("an answer closes the question it follows", () => {
  const log = [m("1", "vmA", "human", "question"), m("2", "vmA", "human", "question"), m("3", "human", "vmA", "answer")];
  assert.equal(openQuestions(log).size, 0);
  assert.deepEqual([...openQuestions(log.slice(0, 2))], ["1", "2"]);
  assert.deepEqual([...openQuestions([...log.slice(0, 1), m("3", "human", "vmB", "answer")])], ["1"]);
  assert.equal(openQuestions([m("1", "vmA", "human", "question", { outcome: "rejected" })]).size, 0);
  // An answer that names its question closes that one only.
  assert.deepEqual([...openQuestions([...log.slice(0, 2), m("3", "human", "vmA", "answer", { refs: ["2"] })])], ["1"]);
});

test("merging messages dedupes by id and keeps order", () => {
  const out = mergeMessages([m("2", "a", "b", "x"), m("1", "a", "b", "x")], [m("2", "a", "b", "x"), m("3", "a", "b", "x")]);
  assert.deepEqual(out.map((x) => x.id), ["1", "2", "3"]);
});

test("feed lines: a refusal is marked", () => {
  const f = feedItem("mime", "1", { from: "vmA", to: "human", type: "finding", outcome: "rejected", reason: "no source" });
  assert.equal(f.kind, "refused");
  assert.match(f.text, /no source/);
  assert.equal(feedItem("regisseur", "2", { event: "ticket.state", ticket: "t", from: "queued", to: "blocked" }).kind, "blocked");
});

test("regisseur's errors and notices are not refusals", () => {
  const kind = (event: string) => feedItem("regisseur", "1", { event, ticket: "t" }).kind;
  assert.equal(kind("error"), "fault");
  assert.equal(kind("not-ready"), "told");
  assert.equal(kind("conflict"), "told");
  assert.equal(kind("turn.ended"), "plain");
});

test("a ticket's messages are found by ROLE:VM endpoints", () => {
  const t: Ticket = { ticket: "t1", agents: [agent({ vm: "c6171bbd" })] };
  assert.ok(related(m("1", "worker:c6171bbd", "human", "question"), t));
  assert.ok(related(m("2", "human", "worker:c6171bbd", "answer"), t));
  assert.ok(related(m("3", "human", "worker:zzzz", "answer", { refs: ["t1"] }), t));
  assert.ok(!related(m("4", "worker:other", "human", "question"), t));
  assert.ok(!related(m("5", "reviewer:c6171bbd", "human", "finding"), t));
});

test("a finished ticket's agents are found by its task in the record", () => {
  const t: Ticket = { ticket: "t1", state: "done", agents: [] };
  const log = [
    m("1", "system", "worker:c6171bbd", "task", { refs: ["https://github.com/o/work/blob/HEAD/tickets/t1.md"] }),
    m("2", "system", "worker:other", "task", { refs: ["https://github.com/o/work/blob/HEAD/tickets/t2.md"] }),
    m("3", "worker:c6171bbd", "human", "question"),
    m("4", "human", "worker:c6171bbd", "answer"),
    m("5", "worker:other", "human", "question"),
  ];
  const ends = endpoints(t, log);
  assert.deepEqual([...ends], ["worker:c6171bbd"]);
  assert.deepEqual(log.filter((x) => related(x, t, ends)).map((x) => x.id), ["1", "3", "4"]);
});

test("finished tickets are set apart, newest first, those with no time last", () => {
  const ts: Ticket[] = [
    { ticket: "old", state: "done", finished: "2026-01-01T00:00:00Z" },
    { ticket: "q", state: "queued" },
    { ticket: "lost", state: "done" },
    { ticket: "new", state: "cancelled", finished: "2026-02-01T00:00:00Z" },
  ];
  const { open, finished } = splitTickets(ts);
  assert.deepEqual(open.map((t) => t.ticket), ["q"]);
  assert.deepEqual(finished.map((t) => t.ticket), ["new", "old", "lost"]);
});

test("a ULID's time, and how long a wait is said", () => {
  // 2026-11-29T00:00:00Z is 1795910400000 ms.
  const ms = 1795910400000;
  const id = ms.toString(32).padStart(10, "0").toUpperCase().replace(/./g, (c) => "0123456789ABCDEFGHJKMNPQRSTVWXYZ"["0123456789ABCDEFGHIJKLMNOPQRSTUV".indexOf(c)]) + "0".repeat(16);
  assert.equal(ulidTime(id), ms);
  assert.equal(ulidTime("nope"), undefined);
  assert.equal(ulidTime("0".repeat(26)), undefined);
  assert.equal(formatWait(42_000), "42s");
  assert.equal(formatWait(5 * 60_000 + 9_000), "5m");
  assert.equal(formatWait(3 * 3600_000 + 20 * 60_000), "3h 20m");
  assert.equal(formatWait(2 * 86400_000 + 4 * 3600_000), "2d 4h");
  assert.equal(formatWait(-5), "0s");
});

test("the questions waiting are the open tickets' agents' asks, longest wait first", () => {
  const ms = 1795910400000;
  const ulid = (t: number) => t.toString(32).padStart(10, "0").toUpperCase().replace(/./g, (c) => "0123456789ABCDEFGHJKMNPQRSTVWXYZ"["0123456789ABCDEFGHIJKLMNOPQRSTUV".indexOf(c)]) + "0".repeat(16);
  const ts: Ticket[] = [
    { ticket: "new", state: "in-flight", agents: [agent({ waiting_for_answer: ulid(ms + 60_000) })] },
    { ticket: "old", title: "Old one", state: "in-flight", agents: [agent({ waiting_for_answer: ulid(ms) })] },
    { ticket: "busy", state: "in-flight", agents: [agent()] },
    { ticket: "gone", state: "cancelled", agents: [agent({ waiting_for_answer: ulid(ms) })] },
  ];
  const w = waiting(ts, ms + 120_000);
  assert.deepEqual(w.map((x) => [x.ticket, x.waited]), [["old", 120_000], ["new", 60_000]]);
  assert.equal(w[0].title, "Old one");
  assert.equal(waiting([{ ticket: "x", state: "in-flight", agents: [agent({ waiting_for_answer: "not-a-ulid" })] }], ms)[0].waited, undefined);
});
