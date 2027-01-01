import assert from "node:assert/strict";
import { test } from "node:test";
import { attention, openQuestions, waiting, waitingForYou, type Agent, type Message, type Ticket } from "./model.ts";
import { canPost, closedCount, conversations, humanTypes, roomConversation, roomOfTicket, standing, withRoomWaits, type Room } from "./rooms.ts";

const m = (id: string, from: string, to: string, type: string, o: Partial<Message> = {}): Message => ({ id, from, to, type, body: { text: id }, ...o });
const room = (o: Partial<Room> = {}): Room => ({ name: "ticket:t1", human: { post: ["answer", "note"], read: true }, closed: false, ...o });
const agent: Agent = { role: "worker", vm: "vm1", status: "active", turns: 1, tokens: 1, in_turn: false };
const ticket = (o: Partial<Ticket> = {}): Ticket => ({ ticket: "t1", state: "in-flight", agents: [agent], ...o });

test("a room's posts and the system's direct messages are merged in time order", () => {
  const posts = [m("01B", "worker:vm1", "room:ticket:t1", "question"), m("01D", "human", "room:ticket:t1", "answer", { re: "01B" })];
  const direct = [
    m("01A", "system", "worker:vm1", "task"),
    m("01C", "system", "worker:vm1", "progress"),
    m("01E", "system", "worker:vm1", "review"),
    // Not the system's: the room has these now.
    m("01X", "worker:vm1", "human", "question"),
    m("01Y", "human", "worker:vm1", "note"),
    m("01P", "worker:vm1", "system", "propose-ticket"),
  ];
  const all = roomConversation(posts, direct);
  assert.deepEqual(
    all.map((x) => x.id),
    ["01A", "01B", "01C", "01D", "01E", "01P"],
  );
  // Seen twice (a fetch and the stream): once.
  assert.equal(roomConversation([...posts, posts[0]!], direct).length, 6);
});

test("the box offers only the types the human may post in the room", () => {
  assert.deepEqual(humanTypes(room()), ["answer", "note"]);
  assert.equal(canPost(room({ human: { post: ["note"] } }), "answer"), false);
  assert.equal(canPost(room({ human: { post: ["note"] } }), "note"), true);
  assert.deepEqual(humanTypes(room({ human: null })), [], "the human isn't a member");
  assert.deepEqual(humanTypes(room({ closed: true })), [], "a closed room takes no post");
  assert.deepEqual(humanTypes(undefined), []);
  assert.equal(roomOfTicket([room()], "t1")?.name, "ticket:t1");
  assert.equal(roomOfTicket([room()], "t2"), undefined);
});

test("an answer in a room closes the question its re names, and only that one", () => {
  const log = [m("01A", "worker:vm1", "room:ticket:t1", "question"), m("01B", "worker:vm1", "room:ticket:t1", "question")];
  assert.deepEqual([...openQuestions(log)], ["01A", "01B"]);
  const answered = [...log, m("01C", "human", "room:ticket:t1", "answer", { re: "01B" })];
  assert.deepEqual([...openQuestions(answered)], ["01A"]);
  // One that names nothing closes the earlier ones of its room.
  assert.equal(openQuestions([...log, m("01C", "human", "room:ticket:t1", "answer")]).size, 0);
  // Another room's questions stay open.
  assert.deepEqual([...openQuestions([...log, m("01C", "human", "room:ticket:t2", "answer")])], ["01A", "01B"]);
  // A refused answer closes nothing.
  assert.equal(openQuestions([...log, m("01C", "human", "room:ticket:t1", "answer", { re: "01A", outcome: "refused" })]).size, 2);
});

test("a question in a room counts as waiting, as a direct one does", () => {
  const rooms = [room({ waiting: { message: "01HZZZZZZZZZZZZZZZZZZZZZZZ", type: "question", from: "worker:vm1" } })];
  const plain = [ticket()];
  assert.equal(waitingForYou(plain), 0);
  const list = withRoomWaits(plain, rooms);
  assert.equal(attention(list[0]!), "question");
  assert.equal(waitingForYou(list), 1);
  const w = waiting(list, Date.now());
  assert.equal(w.length, 1);
  assert.equal(w[0]!.kind, "question");
  assert.equal(w[0]!.question, "01HZZZZZZZZZZZZZZZZZZZZZZZ");
  // A proposal of a review waits as a review.
  const review = withRoomWaits(plain, [room({ waiting: { message: "01J", type: "propose-review" } })]);
  assert.equal(attention(review[0]!), "review");
  // The agent's own wait, and a ticket with no room or no waiting, are left as they were.
  const own = [ticket({ agents: [{ ...agent, waiting_for_human: { message: "01OWN", type: "question" } }] })];
  assert.equal(withRoomWaits(own, rooms)[0]!.agents![0]!.waiting_for_human!.message, "01OWN");
  assert.equal(withRoomWaits(plain, [room({ name: "ticket:other", waiting: { message: "01Q", type: "question" } })]), plain);
  assert.equal(withRoomWaits(plain, [room()]), plain);
  assert.equal(withRoomWaits(plain, undefined), plain);
  // It isn't changed in place.
  assert.equal(plain[0]!.agents![0]!.waiting_for_human, undefined);
});

const lead = (o: Partial<Ticket> = {}): Ticket => ({ ticket: "lead-1203-2031", title: "Zoom", role: "lead", state: "in-flight", agents: [{ ...agent, role: "lead" }], ...o });
const choices = { roles: [{ role: "worker", repos: [], delivers: "pull-request" }, { role: "lead", repos: [], delivers: "messages" }] } as never;
const keys = (c: ReturnType<typeof conversations>) => c.map((x) => x.key);

test("the list puts what waits on the human first, then the most recent", () => {
  const rooms = [
    room({ name: "ticket:a", last: "2026-12-03T10:00:00Z" }),
    room({ name: "ticket:b", last: "2026-12-01T10:00:00Z", waiting: { message: "M1", type: "question" } }),
    room({ name: "ticket:c", last: "2026-12-02T10:00:00Z" }),
    room({ name: "ticket:d", last: "2026-12-04T10:00:00Z", waiting: { message: "M2", type: "propose-review" } }),
  ];
  const tickets = ["a", "b", "c", "d"].map((t) => ticket({ ticket: t, title: `T ${t}` }));
  const list = conversations(rooms, tickets);
  assert.deepEqual(keys(list), ["d", "b", "a", "c"]);
  assert.deepEqual(list.map((x) => x.waiting), [true, true, false, false]);
  assert.equal(list[0]!.title, "T d");
  assert.equal(list[0]!.role, undefined);
});

test("closed rooms of finished tickets are left out until asked for", () => {
  const rooms = [room({ name: "ticket:a" }), room({ name: "ticket:done", closed: true }), room({ name: "ticket:gone", closed: true })];
  const tickets = [ticket({ ticket: "a" }), ticket({ ticket: "done", state: "done" })];
  assert.deepEqual(keys(conversations(rooms, tickets)), ["a"]);
  assert.deepEqual(keys(conversations(rooms, tickets, undefined, true)).sort(), ["a", "done", "gone"]);
  assert.equal(closedCount(rooms, tickets), 2);
  assert.equal(conversations(rooms, tickets, undefined, true).find((x) => x.key === "done")!.closed, true);
});

test("a room the human isn't in is not listed", () => {
  assert.deepEqual(keys(conversations([room({ human: null })], [ticket()])), []);
});

test("without templates each lead ticket is a direct conversation; rooms take over its entry", () => {
  const tickets = [lead(), ticket({ ticket: "w1", role: "worker" }), lead({ ticket: "lead-old", state: "done", finished: "2026-12-01T00:00:00Z" }), lead({ ticket: "lead-draft", state: "draft", agents: [] })];
  const list = conversations([], tickets, choices);
  assert.deepEqual(keys(list), ["lead-1203-2031"]);
  assert.equal(list[0]!.room, undefined);
  assert.equal(list[0]!.role, "lead");
  assert.deepEqual(keys(conversations(undefined, tickets, choices, true)), ["lead-old", "lead-1203-2031"]);
  assert.equal(closedCount(undefined, tickets, choices), 1);
  // Once it has a room, one entry, from the room.
  const withRoom = conversations([room({ name: "ticket:lead-1203-2031", last: "2026-12-05T00:00:00Z" })], tickets, choices);
  assert.equal(withRoom.length, 1);
  assert.ok(withRoom[0]!.room);
  // A lead that waits on the human sorts first.
  const asking = lead({ agents: [{ ...agent, role: "lead", waiting_for_answer: "Q" }] });
  assert.deepEqual(keys(conversations([], [ticket({ ticket: "x" , role: "lead"}), asking], choices)), ["lead-1203-2031", "x"]);
});

test("a proposed review waits only while the ticket of its pull request is in review", () => {
  const pr = "https://github.com/o/r/pull/7";
  const rooms = [room({ waiting: { message: "01J", type: "propose-review", from: "worker:vm1", pull_request: pr } })];
  const lead = ticket();
  const reviewed = (state: string): Ticket => ({ ticket: "w", state, pull_request: pr });
  assert.equal(attention(withRoomWaits([lead, reviewed("review")], rooms)[0]!), "review");
  for (const state of ["done", "cancelled", "in-flight"]) {
    const list = [lead, reviewed(state)];
    assert.equal(withRoomWaits(list, rooms), list, state);
  }
  const alone = [lead];
  assert.equal(withRoomWaits(alone, rooms), alone, "its ticket isn't listed");
  // A question, or a proposal that names no pull request, is as before.
  assert.equal(standing({ message: "01Q", type: "question" }, []) !== undefined, true);
  assert.equal(standing({ message: "01J", type: "propose-review" }, []) !== undefined, true);
  assert.equal(standing(null, []), undefined);
  // A review regisseur posted for the proposal ends the wait, though its ticket is still in review.
  const wait = { message: "01J", type: "propose-review", pull_request: "https://github.com/o/r/pull/3" };
  const inReview = [{ ticket: "w", state: "review", pull_request: wait.pull_request }] as never;
  assert.notEqual(standing(wait, inReview, new Set()), undefined);
  assert.notEqual(standing(wait, inReview, new Set(["01Z"])), undefined);
  assert.equal(standing(wait, inReview, new Set(["01J"])), undefined);
});

test("the members line says each member's role, you for the human, and (reads) for one that can't post", async () => {
  const { membersLine } = await import("./rooms.ts");
  const room = { name: "ticket:t1", members: { "worker:ab12": { post: ["question"] }, human: { post: ["answer", "note"] }, "lead:cd34": { read: true, post: [] } } };
  assert.equal(membersLine(room), "worker · you · lead (reads)");
  assert.equal(membersLine({ name: "ticket:t2", members: {} }), undefined);
  assert.equal(membersLine({ name: "ticket:t3" }), undefined);
});
