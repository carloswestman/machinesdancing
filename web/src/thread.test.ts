import test from "node:test";
import assert from "node:assert/strict";
import { bodyText, formatSeconds, timelineRow, type Message } from "./model.ts";
import { boxFor, threadItems, toWord, typeWord, whoWord } from "./thread.ts";
import { conversations, type Room } from "./rooms.ts";

const msg = (id: string, at: string, o: Partial<Message> = {}): Message => ({ id, at, from: "worker:cfb213e9", to: "room:ticket:t1", type: "progress", body: { text: id }, ...o });

test("events sit among the messages in time order, a turn as one line", () => {
  const items = threadItems(
    [msg("m1", "2026-12-20T10:00:00Z"), msg("m2", "2026-12-20T10:10:00Z", { type: "question" })],
    [
      { event: "ticket.state", from: "draft", to: "queued", at: "2026-12-20T09:59:00Z" },
      { event: "turn.started", turn: 1, vm: "v", at: "2026-12-20T10:01:00Z" },
      { event: "turn.ended", turn: 1, vm: "v", seconds: 120, at: "2026-12-20T10:03:00Z" },
      { event: "agent.blocked", vm: "v", reason: "out of turns", at: "2026-12-20T10:20:00Z" },
    ],
    Date.now(),
  );
  assert.deepEqual(
    items.map((x) => (x.kind === "message" ? x.m.id : x.row.title)),
    ["draft → queued", "m1", "turn 1 · 2m", "m2", "agent blocked"],
  );
});

test("an event with no time stays after the one before it; the system's own messages stand for not-ready and conflict events", () => {
  const items = threadItems([msg("m1", "2026-12-20T10:00:00Z")], [{ event: "branch.updated", at: "2026-12-20T10:05:00Z" }, { event: "error", error: "x" }, { event: "not-ready", at: "2026-12-20T10:06:00Z" }]);
  assert.deepEqual(items.map((x) => x.kind), ["message", "event", "event"]);
});

test("events are in words: no dotted names, no ? →, no trailing 0s", () => {
  assert.equal(timelineRow({ event: "agent.blocked", vm: "v", reason: "no progress" }).title, "agent blocked");
  assert.equal(timelineRow({ event: "agent.blocked", vm: "v", reason: "no progress" }).kind, "blocked");
  assert.equal(timelineRow({ event: "some.new-thing" }).title, "some new thing");
  assert.equal(timelineRow({ event: "ticket.state", to: "queued" }).title, "created as queued");
  assert.equal(formatSeconds(120), "2m");
  assert.equal(formatSeconds(125), "2m 5s");
  assert.equal(formatSeconds(45), "45s");
});

test("a reason is text, never JSON", () => {
  assert.equal(bodyText({ id: "a", from: "system", type: "not-ready", body: { reason: "the head moved" } }), "the head moved");
  assert.equal(bodyText({ id: "a", from: "system", type: "task", body: { text: "do it" } }), "do it");
});

test("headers and chips are in words", () => {
  assert.equal(whoWord("human"), "you");
  assert.equal(whoWord("worker:cfb213e9"), "worker");
  assert.equal(whoWord("lead:ab12cd34"), "lead");
  assert.equal(whoWord("system"), "system");
  const m = msg("m", "2026-12-20T10:00:00Z");
  assert.equal(toWord(m), undefined, "no room address inside a room");
  assert.equal(toWord({ ...m, from: "system", to: "worker:cfb213e9" }), "worker");
  const word = (type: string, from = "worker:x") => typeWord({ ...m, type, from });
  assert.deepEqual(
    [word("progress"), word("question"), word("note", "human"), word("propose-review", "lead:x"), word("propose-ticket"), word("not-ready", "system")],
    ["update", "question", "your note", "proposed review", "proposed ticket", "not ready"],
  );
});

test("one box at a time: the answer box while a question is open, the note box otherwise", () => {
  const q = msg("q1", "2026-12-20T10:00:00Z", { type: "question" });
  assert.deepEqual(boxFor([q], { answer: true, note: true }), { box: "answer", question: "q1" });
  assert.deepEqual(boxFor([q], { answer: false, note: true }), { box: "note" });
  const answered = [q, msg("a1", "2026-12-20T10:05:00Z", { type: "answer", from: "human", re: "q1" })];
  assert.deepEqual(boxFor(answered, { answer: true, note: true }), { box: "note" });
  assert.equal(boxFor(answered, { answer: true, note: false }), undefined);
});

test("the list says for what a conversation waits", () => {
  const room = (name: string, waiting?: Room["waiting"]): Room => ({ name: `ticket:${name}`, human: { post: ["note"] }, waiting, last: "2026-12-20T10:00:00Z" });
  const list = conversations(
    [
      room("quiet"),
      { ...room("q", { message: "m", type: "question" }), last: "2026-12-19T10:00:00Z" },
      room("r", { message: "m", type: "propose-review", pull_request: "https://github.com/a/b/pull/1" }),
    ],
    [],
  );
  assert.deepEqual(list.map((c) => [c.key, c.waitFor]), [["r", "review to post"], ["q", "question"], ["quiet", undefined]]);
});
