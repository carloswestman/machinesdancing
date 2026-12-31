import assert from "node:assert/strict";
import { test } from "node:test";
import { attention, openQuestions, waiting, waitingForYou, type Agent, type Message, type Ticket } from "./model.ts";
import { canPost, humanTypes, roomConversation, roomOfTicket, withRoomWaits, type Room } from "./rooms.ts";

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
  ];
  const all = roomConversation(posts, direct);
  assert.deepEqual(
    all.map((x) => x.id),
    ["01A", "01B", "01C", "01D", "01E"],
  );
  // Seen twice (a fetch and the stream): once.
  assert.equal(roomConversation([...posts, posts[0]!], direct).length, 5);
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
